//! Lecture des alertes e-mail que l'utilisateur transfère à son adresse Enunclic.
//!
//! Seuls les liens directs vers une offre sont reconnus. Un lien de suivi, qui redirige vers
//! l'offre, est ignoré : le résoudre obligerait à visiter le site.

use enunclic_domain::text::normalize;
use mail_parser::MessageParser;
use scraper::{Html, Selector};

use crate::offer_url::{self, OfferUrl};

const MAX_OFFERS: usize = 50;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Alert {
    pub message_id: Option<String>,
    /// Code demandé par Gmail pour activer un transfert automatique.
    pub forwarding_code: Option<String>,
    pub offers: Vec<AlertOffer>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AlertOffer {
    pub link: OfferUrl,
    pub title: String,
}

/// `None` si le message est illisible.
#[must_use]
pub fn parse(raw: &[u8]) -> Option<Alert> {
    let message = MessageParser::default().parse(raw)?;
    let from = message
        .from()
        .and_then(|from| from.first())
        .and_then(|from| from.address());
    let mut alert = Alert {
        message_id: message.message_id().map(str::to_owned),
        forwarding_code: from
            .filter(|from| from.eq_ignore_ascii_case("forwarding-noreply@google.com"))
            .and_then(|_| message.subject())
            .and_then(gmail_code),
        offers: Vec::new(),
    };
    for index in 0..message.html_body_count() {
        if let Some(html) = message.body_html(index) {
            read_links(&html, &mut alert.offers);
        }
    }
    alert.offers.retain(|offer| !offer.title.is_empty());
    alert.offers.truncate(MAX_OFFERS);
    Some(alert)
}

/// « (#123456789) Gmail Forwarding Confirmation… »
fn gmail_code(subject: &str) -> Option<String> {
    let code: String = subject
        .split_once('#')?
        .1
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    (6..=12).contains(&code.len()).then_some(code)
}

fn read_links(html: &str, offers: &mut Vec<AlertOffer>) {
    let Ok(links) = Selector::parse("a[href]") else {
        return;
    };
    for link in Html::parse_document(html).select(&links) {
        let Some(url) = link.value().attr("href").and_then(offer_url::parse) else {
            continue;
        };
        let text = link.text().collect::<Vec<_>>().join(" ");
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let title: String = if is_button(&text) {
            String::new()
        } else {
            text.chars().take(200).collect()
        };
        // Une même offre a souvent plusieurs liens : logo, intitulé, bouton.
        match offers.iter_mut().find(|offer| offer.link == url) {
            Some(known) if known.title.is_empty() => known.title = title,
            Some(_) => {}
            None => offers.push(AlertOffer { link: url, title }),
        }
    }
}

fn is_button(text: &str) -> bool {
    let text = normalize(text);
    [
        "voir",
        "postuler",
        "je postule",
        "decouvrir",
        "consulter",
        "en savoir plus",
        "lire",
    ]
    .iter()
    .any(|start| text.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALERT: &str = "From: Alertes <alertes@exemple.fr>\r\n\
        Message-ID: <abc@exemple.fr>\r\n\
        Subject: 2 nouvelles offres\r\n\
        MIME-Version: 1.0\r\n\
        Content-Type: text/html; charset=utf-8\r\n\
        Content-Transfer-Encoding: 8bit\r\n\r\n\
        <p>Bonjour</p>\
        <a href=\"https://www.apec.fr/candidat/recherche-emploi.html/emploi/detail-offre/1W?utm=a\"><img></a>\
        <a href=\"https://www.apec.fr/candidat/recherche-emploi.html/emploi/detail-offre/1W?utm=b\">\
        Contrôleur  de\r\n gestion <b>F/H</b></a>\
        <a href=\"https://www.apec.fr/candidat/recherche-emploi.html/emploi/detail-offre/1W\">Voir l'offre</a>\
        <a href=\"https://www.hellowork.com/fr-fr/emplois/22.html\">Voir l'offre</a>\
        <a href=\"https://suivi.exemple.fr/clic?u=1\">Directeur financier</a>\
        <a href=\"https://www.apec.fr/desinscription\">Se désinscrire</a>";

    #[test]
    fn direct_links_with_a_title_become_offers() {
        let alert = parse(ALERT.as_bytes()).unwrap();
        assert_eq!(alert.message_id.as_deref(), Some("abc@exemple.fr"));
        let titles: Vec<&str> = alert.offers.iter().map(|o| o.title.as_str()).collect();
        assert_eq!(titles, ["Contrôleur de gestion F/H"]);
        assert_eq!(alert.forwarding_code, None);
    }

    #[test]
    fn only_google_can_provide_a_forwarding_code() {
        let mail = |from: &str| {
            format!("From: {from}\r\nSubject: (#123456789) Gmail Forwarding Confirmation\r\n\r\nx")
        };
        let code = |from: &str| parse(mail(from).as_bytes()).unwrap().forwarding_code;
        assert_eq!(
            code("forwarding-noreply@google.com").as_deref(),
            Some("123456789")
        );
        assert_eq!(code("forwarding-noreply@google.com.pirate.fr"), None);
    }

    #[test]
    fn unreadable_messages_do_not_panic() {
        for raw in [
            &b""[..],
            b"\xff\xfe\x00",
            b"Content-Type: multipart/mixed; boundary=x\r\n\r\n--x",
        ] {
            let _ = parse(raw);
        }
    }
}
