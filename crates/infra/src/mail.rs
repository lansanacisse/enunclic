//! E-mails de service. Volontairement neutres : ils peuvent s'afficher sur un écran partagé.

use std::sync::{Arc, Mutex, PoisonError};

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::{Mailbox, header::ContentType},
};
use secrecy::{ExposeSecret, SecretString};

use crate::{InfraError, Result};

#[derive(Debug, Clone)]
pub enum Mail {
    VerifyEmail { code: String },
    AlreadyRegistered,
    ResetPassword { code: String },
}

impl Mail {
    fn subject(&self) -> &'static str {
        match self {
            Self::VerifyEmail { .. } => "Votre code Enunclic",
            Self::AlreadyRegistered => "Votre compte Enunclic",
            Self::ResetPassword { .. } => "Changer votre mot de passe Enunclic",
        }
    }

    fn body(&self) -> String {
        match self {
            Self::VerifyEmail { code } => format!(
                "Bonjour,\n\nVotre code de confirmation est {code}. Il est valable une heure.\n\n\
                 Si vous n'avez pas demandé ce code, ignorez ce message.\n"
            ),
            Self::AlreadyRegistered => "Bonjour,\n\nUne inscription vient d'être demandée avec \
                 votre adresse, qui a déjà un compte. Vous pouvez vous connecter, ou changer \
                 votre mot de passe si vous l'avez oublié.\n\n\
                 Si la demande ne vient pas de vous, ignorez ce message.\n"
                .to_owned(),
            Self::ResetPassword { code } => format!(
                "Bonjour,\n\nVotre code pour changer de mot de passe est {code}. Il est valable \
                 une heure.\n\nSi vous n'avez rien demandé, votre mot de passe reste inchangé.\n"
            ),
        }
    }
}

type Captured = Arc<Mutex<Vec<(String, Mail)>>>;

#[derive(Clone)]
pub enum Mailer {
    Smtp {
        transport: AsyncSmtpTransport<Tokio1Executor>,
        from: Box<Mailbox>,
    },
    /// Garde les messages en mémoire, pour les tests.
    Capture(Captured),
}

impl Mailer {
    pub fn smtp(url: &SecretString, from: &str) -> Result<Self> {
        let transport = AsyncSmtpTransport::<Tokio1Executor>::from_url(url.expose_secret())
            .map_err(|_| InfraError::Mail("adresse SMTP invalide"))?
            .timeout(Some(std::time::Duration::from_secs(10)))
            .build();
        let from = from
            .parse()
            .map_err(|_| InfraError::Mail("expéditeur invalide"))?;
        Ok(Self::Smtp {
            transport,
            from: Box::new(from),
        })
    }

    #[must_use]
    pub fn capture() -> Self {
        Self::Capture(Captured::default())
    }

    #[must_use]
    pub fn captured(&self) -> Vec<(String, Mail)> {
        match self {
            Self::Smtp { .. } => Vec::new(),
            Self::Capture(sent) => sent.lock().unwrap_or_else(PoisonError::into_inner).clone(),
        }
    }

    pub async fn send(&self, to: &str, mail: Mail) -> Result<()> {
        match self {
            Self::Capture(sent) => {
                sent.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((to.to_owned(), mail));
            }
            Self::Smtp { transport, from } => {
                let message = Message::builder()
                    .from(from.as_ref().clone())
                    .to(to
                        .parse()
                        .map_err(|_| InfraError::Mail("destinataire invalide"))?)
                    .subject(mail.subject())
                    .header(ContentType::TEXT_PLAIN)
                    .body(mail.body())
                    .map_err(|_| InfraError::Mail("message invalide"))?;
                // L'erreur SMTP d'origine peut citer l'adresse : elle n'est pas transmise.
                transport
                    .send(message)
                    .await
                    .map_err(|_| InfraError::Mail("serveur SMTP"))?;
            }
        }
        Ok(())
    }
}
