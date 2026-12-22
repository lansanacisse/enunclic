//! Reconnaît l'adresse d'une offre et la débarrasse de ses paramètres de suivi.
//!
//! L'adresse est seulement lue : Enunclic n'ouvre jamais ces pages.

use enunclic_domain::offer::OfferSource;
use reqwest::Url;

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
