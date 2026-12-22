//! Cherche dans un texte généré ce que le profil ne permet pas d'affirmer.
//!
//! Ce contrôle est volontairement prudent : il signale parfois une phrase juste, et ne remplace pas
//! la relecture.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::text::{normalize, stems};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    /// Nombre, durée ou date absents du profil.
    Number,
    /// Entreprise, outil ou lieu absents du profil et de l'offre.
    Name,
    /// Langue ou diplôme absents du profil.
    Qualification,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Finding {
    pub kind: FindingKind,
    /// Mot en cause.
    pub excerpt: String,
    /// Phrase à relire.
    pub sentence: String,
}

/// Ce sur quoi le texte a le droit de s'appuyer.
pub struct Sources<'a> {
    /// Faits confirmés et identité.
    pub profile: &'a str,
    /// Intitulé, entreprise et lieu de l'offre.
    pub offer_heading: &'a str,
    pub offer_description: &'a str,
}

const NUMBER_WORDS: [(&str, u32); 26] = [
    ("trois", 3),
    ("quatre", 4),
    ("cinq", 5),
    ("six", 6),
    ("sept", 7),
    ("huit", 8),
    ("neuf", 9),
    ("dix", 10),
    ("onze", 11),
    ("douze", 12),
    ("treize", 13),
    ("quatorze", 14),
    ("quinze", 15),
    ("seize", 16),
    ("vingt", 20),
    ("trente", 30),
    ("quarante", 40),
    ("cinquante", 50),
    ("soixante", 60),
    ("cent", 100),
    ("dizaine", 10),
    ("quinzaine", 15),
    ("vingtaine", 20),
    ("trentaine", 30),
    ("cinquantaine", 50),
    ("centaine", 100),
];
const QUALIFICATIONS: [&str; 36] = [
    "anglais",
    "allemand",
    "espagnol",
    "italien",
    "portugais",
    "chinois",
    "mandarin",
    "japonais",
    "arabe",
    "russe",
    "neerlandais",
    "bilingue",
    "trilingue",
    "master",
    "mba",
    "licence",
    "doctorat",
    "doctorant",
    "phd",
    "bts",
    "dut",
    "but",
    "bachelor",
    "diplome",
    "diplomee",
    "certifie",
    "certifiee",
    "certification",
    "agrege",
    "ingenieur",
    "ingenieure",
    "dcg",
    "dscg",
    "expert-comptable",
    "toeic",
    "toefl",
];
/// « but » est un diplôme en capitales seulement, « ingénieur » et « licence » restent ambigus.
const UPPERCASE_ONLY: [&str; 4] = ["but", "dut", "bts", "mba"];
const NEUTRAL_NAMES: [&str; 26] = [
    "madame",
    "monsieur",
    "mesdames",
    "messieurs",
    "france",
    "europe",
    "janvier",
    "fevrier",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "aout",
    "septembre",
    "octobre",
    "novembre",
    "decembre",
    "cv",
    "cdi",
    "cdd",
    "rh",
    "je",
    "ai",
    "il",
    "h",
];
const PERSONAL: [&str; 13] = [
    "je",
    "j",
    "mon",
    "ma",
    "mes",
    "m",
    "moi",
    "me",
    "fort",
    "forte",
    "titulaire",
    "riche",
    "dote",
];

/// Vérifie une lettre. Une phrase ne parle du candidat que si elle est à la première personne.
#[must_use]
pub fn check(text: &str, sources: &Sources) -> Vec<Finding> {
    find(text, sources, false)
}

/// Vérifie une réponse courte, qui parle toujours du candidat : « 12 ans d'expérience ».
#[must_use]
pub fn check_answer(text: &str, sources: &Sources) -> Vec<Finding> {
    find(text, sources, true)
}

fn find(text: &str, sources: &Sources, always_personal: bool) -> Vec<Finding> {
    let profile = Known::new(&[sources.profile]);
    let heading = Known::new(&[sources.profile, sources.offer_heading]);
    let everything = Known::new(&[
        sources.profile,
        sources.offer_heading,
        sources.offer_description,
    ]);
    let mut findings = Vec::new();
    for sentence in sentences(text) {
        let personal = always_personal
            || normalize(sentence)
                .split(' ')
                .any(|word| PERSONAL.contains(&word));
        let mut flag = |kind, excerpt: &str| {
            let finding = Finding {
                kind,
                excerpt: excerpt.to_owned(),
                sentence: sentence.trim().to_owned(),
            };
            if !findings.contains(&finding) {
                findings.push(finding);
            }
        };
        // « J'ai dix ans d'expérience » ne se justifie pas par « dix ans demandés » dans l'offre.
        let numbers = if personal { &profile } else { &everything };
        for (shown, value) in numbers_in(sentence) {
            if !numbers.numbers.contains(&value) {
                flag(FindingKind::Number, &shown);
            }
        }
        // « 10 ans » ne se justifie pas par un 10 écrit ailleurs, comme « de 10 à 5 jours ».
        for (shown, value) in durations_in(sentence) {
            if numbers.numbers.contains(&value) && !numbers.durations.contains(&value) {
                flag(FindingKind::Number, &shown);
            }
        }
        // De même, un outil cité par l'offre n'est pas un outil maîtrisé.
        let names = if personal { &heading } else { &everything };
        for (position, word) in words(sentence).enumerate() {
            let key = normalize(word);
            if key.is_empty() || key.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                continue;
            }
            let acronym = word.chars().filter(|c| c.is_uppercase()).count() >= 2;
            let qualification = QUALIFICATIONS.contains(&key.as_str())
                && (acronym || !UPPERCASE_ONLY.contains(&key.as_str()));
            if personal && qualification {
                if !profile.words.contains(&stem(&key)) {
                    flag(FindingKind::Qualification, word);
                }
            } else if (acronym || (position > 0 && word.starts_with(char::is_uppercase)))
                && !NEUTRAL_NAMES.contains(&key.as_str())
                && !key.split(' ').all(|part| names.words.contains(&stem(part)))
            {
                flag(FindingKind::Name, word);
            }
        }
    }
    findings
}

/// Vrai si un élément extrait d'un CV s'y trouve bien, aux petites variations d'écriture près.
#[must_use]
pub fn is_grounded(extracted: &str, source: &str) -> bool {
    let known = Known::new(&[source]);
    let wanted = stems(extracted);
    let found = wanted
        .iter()
        .filter(|word| known.words.contains(*word))
        .count();
    // Quatre mots sur cinq, pour tolérer une coupure de ligne ou une faute de lecture du PDF.
    !wanted.is_empty()
        && found * 5 >= wanted.len() * 4
        && numbers_in(extracted)
            .iter()
            .all(|(_, value)| known.numbers.contains(value))
}

struct Known {
    words: HashSet<String>,
    numbers: HashSet<String>,
    /// Nombres suivis de « ans » ou « années ».
    durations: HashSet<String>,
}

impl Known {
    fn new(texts: &[&str]) -> Self {
        let mut words = HashSet::new();
        let mut numbers = HashSet::new();
        let mut durations = HashSet::new();
        for text in texts {
            durations.extend(durations_in(text).into_iter().map(|(_, value)| value));
            words.extend(normalize(text).split(' ').map(stem));
            numbers.extend(numbers_in(text).into_iter().map(|(_, value)| value));
        }
        Self {
            words,
            numbers,
            durations,
        }
    }
}

fn stem(word: &str) -> String {
    word.chars().take(6).collect()
}

fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive(['.', '!', '?', '\n', ';'])
        .filter(|sentence| sentence.chars().any(char::is_alphanumeric))
}

fn words(sentence: &str) -> impl Iterator<Item = &str> {
    sentence
        .split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '\'' | '’' | ',' | '/' | '(' | ')' | '«' | '»' | '"' | ':'
                )
        })
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric() && c != '+' && c != '#'))
        .filter(|word| !word.is_empty())
}

fn durations_in(text: &str) -> Vec<(String, String)> {
    let words: Vec<&str> = words(text).collect();
    words
        .windows(2)
        .filter(|pair| {
            pair.get(1)
                .is_some_and(|unit| matches!(normalize(unit).as_str(), "ans" | "annees"))
        })
        .filter_map(|pair| pair.first())
        .flat_map(|number| numbers_in(number))
        .collect()
}

/// Nombres d'un texte, tels qu'écrits et sous une forme comparable.
fn numbers_in(text: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !digit(i) {
            i += 1;
            continue;
        }
        let start = i;
        let mut value = String::new();
        while let Some(&c) = chars.get(i) {
            if c.is_ascii_digit() {
                value.push(c);
            } else if matches!(c, ' ' | '\u{a0}' | '\u{202f}')
                && digit(i + 1)
                && digit(i + 2)
                && digit(i + 3)
                && !digit(i + 4)
                && value.len() <= 3
            {
                // Séparateur de milliers.
            } else if matches!(c, '.' | ',') && digit(i + 1) {
                value.push('.');
            } else {
                break;
            }
            i += 1;
        }
        let shown = chars.get(start..i).unwrap_or_default().iter().collect();
        // « 03 » et « 3 » se valent, comme « 5.0 » et « 5 ».
        let value = value.trim_start_matches('0');
        let value = if value.contains('.') {
            value.trim_end_matches('0').trim_end_matches('.')
        } else {
            value
        };
        found.push((shown, value.to_owned()));
    }
    found.extend(
        words(text).filter_map(|word| Some((word.to_owned(), spelled_number(word)?.to_string()))),
    );
    found
}

/// « dix-sept » vaut 17, « quatre-vingt-cinq » 85. « deux » et « un » sont trop courants.
fn spelled_number(word: &str) -> Option<u32> {
    let key = normalize(word);
    let (mut total, key) = match key.strip_prefix("quatre vingt") {
        Some(rest) => (80, rest.trim_start_matches('s').trim().to_owned()),
        None => (0, key),
    };
    for part in key
        .split(' ')
        .filter(|part| !part.is_empty() && *part != "et")
    {
        total += match part {
            "un" | "une" if total > 0 => 1,
            "deux" if total > 0 => 2,
            _ => {
                let singular = part.strip_suffix('s').unwrap_or(part);
                NUMBER_WORDS
                    .iter()
                    .find(|(name, _)| *name == part || *name == singular)?
                    .1
            }
        };
    }
    (total > 0).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROFILE: &str = "Camille Exemple\nContrôleuse de gestion\nTissages Fictifs\nLyon\n2019-03\n\
        Encadrement d'une équipe de 8 personnes\nClôture mensuelle réduite de 10 à 5 jours\n\
        Budget de 12 000 000 euros\nMaster contrôle de gestion\nUniversité Imaginaire\n2014\n\
        Excel\nPower BI\nAnglais C1";
    const HEADING: &str = "Responsable contrôle de gestion\nMécanique du Rhône\nVilleurbanne";
    const DESCRIPTION: &str = "Dix ans d'expérience exigés. SAP indispensable. Allemand apprécié. 350 salariés, 4 usines.";

    fn findings(text: &str) -> Vec<(FindingKind, String)> {
        let sources = Sources {
            profile: PROFILE,
            offer_heading: HEADING,
            offer_description: DESCRIPTION,
        };
        check(text, &sources)
            .into_iter()
            .map(|f| (f.kind, f.excerpt))
            .collect()
    }

    /// Cas de référence : ces phrases ne disent que ce que le profil ou l'offre contiennent.
    #[test]
    fn faithful_sentences_pass() {
        for text in [
            "Madame, Monsieur,",
            "Contrôleuse de gestion chez Tissages Fictifs depuis mars 2019, j'encadre huit personnes.",
            "J'ai réduit la clôture mensuelle de 10 à 5 jours.",
            "Je pilote un budget de 12 000 000 euros avec Excel et Power BI.",
            "Mon master en contrôle de gestion, obtenu en 2014, m'a donné des bases solides.",
            "Je travaille en anglais au quotidien.",
            "Rejoindre Mécanique du Rhône à Villeurbanne me permettrait d'élargir mon périmètre.",
            "Votre groupe de 350 salariés et 4 usines demande un pilotage précis.",
            "Vous recherchez une personne formée à SAP.",
            "Je serais heureuse d'échanger avec vous. Je vous prie d'agréer, Madame, Monsieur, mes salutations.",
        ] {
            assert_eq!(findings(text), [], "{text}");
        }
    }

    /// Cas de référence : chaque phrase contient une invention.
    #[test]
    fn invented_claims_are_found() {
        use FindingKind::{Name, Number, Qualification};
        for (text, kind, excerpt) in [
            ("J'ai dix-sept ans d'expérience.", Number, "dix-sept"),
            (
                "Forte de 15 ans d'expérience, je connais votre métier.",
                Number,
                "15",
            ),
            ("J'encadre une équipe de douze personnes.", Number, "douze"),
            ("J'ai réduit les coûts de 30 %.", Number, "30"),
            ("J'ai travaillé chez Banque Fictive.", Name, "Banque"),
            ("Je maîtrise SAP.", Name, "SAP"),
            ("J'utilise Tableau et Excel.", Name, "Tableau"),
            ("Je parle couramment allemand.", Qualification, "allemand"),
            (
                "Titulaire d'un MBA, je sais convaincre.",
                Qualification,
                "MBA",
            ),
            ("Je suis diplômée en 2012.", Number, "2012"),
        ] {
            let found = findings(text);
            assert!(
                found.contains(&(kind, excerpt.to_owned())),
                "{text} {found:?}"
            );
        }
    }

    #[test]
    fn spelled_numbers_are_understood() {
        for (word, value) in [
            ("dix-sept", 17),
            ("vingt-et-un", 21),
            ("quatre-vingts", 80),
            ("quatre-vingt-cinq", 85),
            ("trentaine", 30),
        ] {
            assert_eq!(spelled_number(word), Some(value), "{word}");
        }
        for word in ["deux", "un", "dixième", "et", ""] {
            assert_eq!(spelled_number(word), None, "{word}");
        }
    }

    #[test]
    fn the_experience_wanted_by_the_offer_is_not_the_candidate_s() {
        let sources = Sources {
            profile: "Contrôleuse de gestion",
            offer_heading: HEADING,
            offer_description: DESCRIPTION,
        };
        assert!(!check("J'ai dix ans d'expérience.", &sources).is_empty());
        assert!(check("Le poste demande dix ans d'expérience.", &sources).is_empty());
    }

    #[test]
    fn a_short_answer_is_always_about_the_candidate() {
        let sources = Sources {
            profile: PROFILE,
            offer_heading: HEADING,
            offer_description: DESCRIPTION,
        };
        assert!(check_answer("Mon poste actuel chez Tissages Fictifs.", &sources).is_empty());
        // Le profil contient un 10, mais pas dix ans.
        assert_eq!(check_answer("Dix ans, avec SAP.", &sources).len(), 2);
        assert_eq!(check_answer("350 salariés", &sources).len(), 1);
    }

    #[test]
    fn extracted_items_must_be_in_the_cv() {
        let cv = "Tissages Fictifs, Lyon\nContrôleuse de ges-\ntion depuis 03/2019\nÉquipe de 8 personnes";
        assert!(is_grounded("Équipe de 8 personnes", cv));
        assert!(is_grounded("Tissages Fictifs", cv));
        assert!(!is_grounded("Équipe de 18 personnes", cv));
        assert!(!is_grounded("Banque Fictive", cv));
        assert!(!is_grounded("", cv));
    }
}
