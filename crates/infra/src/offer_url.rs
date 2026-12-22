//! Reconnaît l'adresse d'une offre et la débarrasse de ses paramètres de suivi.
//!
//! L'adresse est seulement lue : Enunclic n'ouvre jamais ces pages.

use enunclic_domain::offer::OfferSource;
use reqwest::Url;

use crate::crypto::sha256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferUrl {
    pub site: OfferSource,
    pub id: String,
    pub url: String,
}

#[must_use]
pub fn parse(raw: &str) -> Option<OfferUrl> {
    let url = Url::parse(raw.trim()).ok()?;
    if url.scheme() != "https" || url.port().is_some() || !url.username().is_empty() {
        return None;
    }
    let host = url.host_str()?;
    let path: Vec<&str> = url
        .path_segments()?
        .filter(|segment| !segment.is_empty())
        .collect();
    let after = |name: &str| {
        path.iter()
            .position(|segment| *segment == name)
            .and_then(|i| path.get(i + 1))
            .copied()
    };
    let (site, id) = match host {
        "www.apec.fr" | "apec.fr" => (OfferSource::Apec, after("detail-offre")?.to_owned()),
        "www.welcometothejungle.com" => (
            OfferSource::Wttj,
            format!("{}/{}", after("companies")?, after("jobs")?),
        ),
        "www.hellowork.com" => (
            OfferSource::Hellowork,
            after("emplois")?.strip_suffix(".html")?.to_owned(),
        ),
        "candidat.francetravail.fr" => (OfferSource::FranceTravail, after("detail")?.to_owned()),
        _ => return None,
    };
    let valid = !id.is_empty()
        && id.len() <= 200
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/'));
    valid.then(|| OfferUrl {
        site,
        id,
        url: format!("https://{host}{}", url.path()),
    })
}

/// Sites dont les annonces ne doivent pas être copiées, le formulaire restant possible à remplir.
/// L'extension tient la même liste, dans `lib/sites.ts`.
const CLOSED: [&str; 6] = [
    "apec.fr",
    "welcometothejungle.com",
    "hellowork.com",
    "linkedin.com",
    "indeed.com",
    "indeed.fr",
];

#[must_use]
pub fn is_closed(raw: &str) -> bool {
    Url::parse(raw.trim())
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .is_some_and(|host| {
            CLOSED
                .iter()
                .any(|site| host == *site || host.ends_with(&format!(".{site}")))
        })
}

/// Paramètres qui suivent le visiteur, sans rapport avec l'offre.
fn is_tracking(name: &str) -> bool {
    name.starts_with("utm_")
        || matches!(
            name,
            "gclid"
                | "fbclid"
                | "msclkid"
                | "mc_cid"
                | "mc_eid"
                | "gh_src"
                | "source"
                | "src"
                | "ref"
        )
}

/// Adresse d'une page quelconque. Deux visites de la même page donnent le même identifiant.
#[must_use]
pub fn any(raw: &str) -> Option<OfferUrl> {
    let mut url = Url::parse(raw.trim()).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    url.host_str()?;
    url.set_fragment(None);
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(name, _)| !is_tracking(name))
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect();
    url.set_query(None);
    if !kept.is_empty() {
        url.query_pairs_mut().extend_pairs(kept);
    }
    let digest = sha256(&[url.as_str().as_bytes()]);
    Some(OfferUrl {
        site: OfferSource::Page,
        id: digest.iter().map(|byte| format!("{byte:02x}")).collect(),
        url: url.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_are_recognized_and_cleaned() {
        for (raw, site, id) in [
            (
                "https://www.apec.fr/candidat/recherche-emploi.html/emploi/detail-offre/175123456W?utm_source=x#a",
                OfferSource::Apec,
                "175123456W",
            ),
            (
                "https://www.welcometothejungle.com/fr/companies/exemple/jobs/controleur_lyon?q=1",
                OfferSource::Wttj,
                "exemple/controleur_lyon",
            ),
            (
                "https://www.hellowork.com/fr-fr/emplois/12345678.html",
                OfferSource::Hellowork,
                "12345678",
            ),
            (
                "https://candidat.francetravail.fr/offres/recherche/detail/199ABCD",
                OfferSource::FranceTravail,
                "199ABCD",
            ),
        ] {
            let parsed = parse(raw).unwrap();
            assert_eq!((parsed.site, parsed.id.as_str()), (site, id));
            assert!(!parsed.url.contains(['?', '#']));
        }
    }

    #[test]
    fn any_page_keeps_what_identifies_its_offer() {
        let one = any("https://emploi.exemple.fr/poste?id=12&utm_source=x#haut").unwrap();
        assert_eq!(one.url, "https://emploi.exemple.fr/poste?id=12");
        assert_eq!(one, any("https://emploi.exemple.fr/poste?id=12").unwrap());
        assert_ne!(
            one.id,
            any("https://emploi.exemple.fr/poste?id=13").unwrap().id
        );
        for raw in [
            "http://emploi.exemple.fr/1",
            "https://moi:secret@exemple.fr/1",
            "javascript:1",
        ] {
            assert_eq!(any(raw), None, "{raw}");
        }
    }

    #[test]
    fn closed_sites_are_recognized_with_their_subdomains() {
        for raw in [
            "https://www.apec.fr/x",
            "https://fr.indeed.com/viewjob?jk=1",
        ] {
            assert!(is_closed(raw), "{raw}");
        }
        assert!(!is_closed("https://emploi.pasapec.fr/x"));
    }

    #[test]
    fn anything_else_is_refused() {
        for raw in [
            "",
            "https://www.apec.fr/",
            "http://www.hellowork.com/fr-fr/emplois/1.html",
            "https://www.hellowork.com.pirate.fr/fr-fr/emplois/1.html",
            "https://www.hellowork.com@pirate.fr/fr-fr/emplois/1.html",
            "javascript:alert(1)",
            "https://www.hellowork.com/fr-fr/emplois/%3Cscript%3E.html",
        ] {
            assert_eq!(parse(raw), None, "{raw}");
        }
    }
}
