//! Ce que les traitements IA ont besoin de savoir d'un compte.

use enunclic_domain::{
    consent::ConsentPurpose,
    criteria::Criteria,
    privacy::Redactor,
    profile::{FactContent, Identity},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    Result,
    crypto::{Keyring, UserKey},
    store::{self, facts::Fact},
};

pub(crate) struct Person {
    pub key: UserKey,
    pub identity: Identity,
    pub criteria: Criteria,
    pub criteria_version: i32,
    pub profile_version: i32,
    /// Seuls les faits relus par l'utilisateur alimentent le modèle.
    pub facts: Vec<Fact>,
    pub redactor: Redactor,
}

impl Person {
    /// `None` si le compte n'existe plus ou n'a pas donné son accord pour l'IA.
    pub async fn load(pool: &PgPool, keyring: &Keyring, user: Uuid) -> Result<Option<Self>> {
        let Some(key) = store::user_key(pool, keyring, user).await? else {
            return Ok(None);
        };
        if !store::consents::has(pool, user, ConsentPurpose::AiProcessing).await? {
            return Ok(None);
        }
        let (identity, profile_version) = store::profile::identity(pool, &key, user).await?;
        let (criteria, criteria_version) = store::criteria::get(pool, &key, user).await?;
        let facts = store::facts::list(pool, &key, user)
            .await?
            .into_iter()
            .filter(|fact| fact.confirmed_at.is_some())
            .collect();
        let redactor = Redactor::new(&identity, criteria.private.current_employer.as_deref());
        Ok(Some(Self {
            key,
            identity,
            criteria,
            criteria_version,
            profile_version,
            facts,
            redactor,
        }))
    }

    /// Faits transmis au modèle, sans rien qui désigne le candidat. `F1` est le premier de la liste.
    pub fn facts_for_model(&self) -> Vec<Value> {
        self.facts
            .iter()
            .enumerate()
            .map(|(index, fact)| {
                let experience = fact
                    .parent_id
                    .and_then(|parent| self.facts.iter().position(|other| other.id == parent))
                    .map(|index| format!("F{}", index + 1));
                let content = match &fact.content {
                    // Le niveau n'est pas du texte libre, il est ajouté à part.
                    FactContent::Language { name, level } => {
                        json!({ "language": name, "level": level })
                    }
                    content => json!(self.redactor.hide(&content.text())),
                };
                json!({
                    "id": format!("F{}", index + 1),
                    "kind": fact.content.kind(),
                    "experience": experience,
                    "content": content,
                })
            })
            .collect()
    }

    /// Texte servant à vérifier ce que le modèle affirme.
    pub fn profile_text(&self) -> String {
        let mut text = self
            .facts
            .iter()
            .map(|fact| match &fact.content {
                FactContent::Language { name, level } => {
                    let level = json!(level);
                    format!("{name} {}", level.as_str().unwrap_or_default())
                }
                content => content.text(),
            })
            .collect::<Vec<_>>();
        let identity = &self.identity;
        text.extend(
            [
                &identity.first_name,
                &identity.last_name,
                &identity.city,
                &identity.headline,
            ]
            .into_iter()
            .flatten()
            .cloned(),
        );
        text.join("\n")
    }
}
