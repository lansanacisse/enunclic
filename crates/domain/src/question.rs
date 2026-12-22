//! Questions d'un formulaire de candidature, et ce qu'il est permis d'en faire.

use garde::Validate;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::text::{contains_words, normalize};

pub const MAX_QUESTIONS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Question {
    /// Intitulé affiché dans le formulaire.
    #[garde(length(chars, min = 2, max = 500))]
    pub label: String,
    /// Choix proposés. Vide pour une réponse libre.
    #[serde(default)]
    #[garde(length(max = 100), inner(length(chars, min = 1, max = 200)))]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Le modèle peut proposer une réponse tirée du parcours.
    Open,
    /// Toujours demandée à l'utilisateur, qui peut la faire retenir. Jamais devinée.
    Ask,
    /// Toujours demandée, jamais envoyée au modèle ni enregistrée.
    Private,
}

/// Mots entiers, déjà normalisés. Le pluriel est à écrire quand il se rencontre.
const PRIVATE: [&str; 34] = [
    "handicap",
    "handicape",
    "handicapee",
    "handicapes",
    "rqth",
    "boeth",
    "disability",
    "disabilities",
    "disabled",
    "etat de sante",
    "problemes de sante",
    "nationalite",
    "nationality",
    "citizenship",
    "titre de sejour",
    "carte de sejour",
    "securite sociale",
    "naissance",
    "birth",
    "date of birth",
    "age",
    "sexe",
    "genre",
    "gender",
    "situation familiale",
    "marital status",
    "nombre d enfants",
    "religion",
    "syndicat",
    "casier",
    "ethnicity",
    "race",
    "veteran",
    "sexual orientation",
];
const SALARY: [&str; 13] = [
    "salaire",
    "salaires",
    "salariale",
    "salariales",
    "salarial",
    "remuneration",
    "remunerations",
    "pretention",
    "pretentions",
    "package",
    "salary",
    "compensation",
    "tjm",
];
const NOTICE: [&str; 2] = ["preavis", "notice period"];
const ASK: [&str; 31] = [
    "disponibilite",
    "disponibilites",
    "disponible",
    "availability",
    "available",
    "date de debut",
    "date d entree",
    "prise de poste",
    "start date",
    "mobilite",
    "deplacement",
    "deplacements",
    "demenager",
    "relocate",
    "relocation",
    "permis",
    "civilite",
    "autorise a travailler",
    "autorisee a travailler",
    "autorisation de travail",
    "work authorization",
    "authorized to work",
    "visa",
    "sponsorship",
    "entendu parler",
    "avez vous connu",
    "hear about",
    "recommande par",
    "coopte",
    "deja postule",
    "deja travaille",
];

fn has(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| contains_words(text, word))
}

impl Question {
    #[must_use]
    pub fn policy(&self) -> Policy {
        policy(&self.label)
    }

    /// Garde la réponse seulement si le formulaire l'accepte, avec l'orthographe du formulaire.
    #[must_use]
    pub fn accept(&self, answer: &str) -> Option<String> {
        let answer = answer.trim();
        if answer.is_empty() {
            return None;
        }
        if self.options.is_empty() {
            return Some(answer.to_owned());
        }
        let wanted = normalize(answer);
        self.options
            .iter()
            .find(|option| option.trim() == answer)
            .or_else(|| {
                self.options
                    .iter()
                    .find(|option| !wanted.is_empty() && normalize(option) == wanted)
            })
            .cloned()
    }
}

#[must_use]
pub fn policy(label: &str) -> Policy {
    let label = normalize(label);
    if has(&label, &PRIVATE) {
        Policy::Private
    } else if has(&label, &SALARY) || has(&label, &NOTICE) || has(&label, &ASK) {
        Policy::Ask
    } else {
        Policy::Open
    }
}

/// Deux intitulés de même clé attendent la même réponse, d'un site à l'autre.
#[must_use]
pub fn key(label: &str) -> String {
    let label = normalize(label);
    // Un intitulé qui réunit deux sujets n'est rapproché d'aucun autre.
    match (has(&label, &SALARY), has(&label, &NOTICE)) {
        (true, false) if has(&label, &["actuel", "actuelle", "actuels", "current"]) => {
            "=salaire actuel".to_owned()
        }
        // « Fixe » et « variable » ne se confondent pas avec le salaire souhaité.
        (true, false) if !has(&label, &["fixe", "variable", "fixed", "bonus", "tjm"]) => {
            "=salaire souhaite".to_owned()
        }
        (false, true) => "=preavis".to_owned(),
        _ => label,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delicate_questions_are_never_left_to_the_model() {
        for label in [
            "Êtes-vous en situation de handicap (RQTH) ?",
            "Date de naissance",
            "Nationalité *",
            "Quel est votre âge ?",
            "Gender",
        ] {
            assert_eq!(policy(label), Policy::Private, "{label}");
        }
        for label in [
            "Vos prétentions salariales",
            "Préavis ?",
            "Quelle est votre date de disponibilité ?",
            "Êtes-vous autorisé à travailler en France ?",
            "Comment avez-vous connu cette offre ?",
        ] {
            assert_eq!(policy(label), Policy::Ask, "{label}");
        }
        for label in [
            "Pourquoi souhaitez-vous nous rejoindre ?",
            "Parlez-nous de votre management",
            "Votre expérience d'un ERP",
        ] {
            assert_eq!(policy(label), Policy::Open, "{label}");
        }
    }

    #[test]
    fn the_same_question_is_recognized_on_another_site() {
        assert_eq!(key("Prétentions salariales *"), key("Salaire souhaité ?"));
        assert_eq!(key("Votre préavis"), key("Durée de préavis (en mois)"));
        assert_ne!(key("Salaire actuel"), key("Salaire souhaité"));
        assert_ne!(key("Préavis et salaire"), key("Préavis"));
        assert_ne!(key("Part variable du salaire"), key("Salaire souhaité"));
    }

    #[test]
    fn only_a_proposed_choice_is_accepted() {
        let question = Question {
            label: "Niveau d'anglais".into(),
            options: vec!["Débutant".into(), "Courant (C1)".into()],
        };
        assert_eq!(
            question.accept("courant (c1) ").as_deref(),
            Some("Courant (C1)")
        );
        assert_eq!(question.accept("Bilingue"), None);
        let free = Question {
            options: vec![],
            ..question
        };
        assert_eq!(free.accept(" Bilingue ").as_deref(), Some("Bilingue"));
        assert_eq!(free.accept("  "), None);
    }
}
