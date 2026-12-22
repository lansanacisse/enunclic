//! Retire d'un texte ce qui désigne le candidat, avant de l'envoyer à un modèle de langage.

use crate::{
    profile::Identity,
    text::{company_core, normalize},
};

const FIRST_NAME: &str = "[PRENOM]";
const LAST_NAME: &str = "[NOM]";
const EMPLOYER: &str = "[EMPLOYEUR]";

/// Remplace des noms par des repères, puis les rétablit dans la réponse.
pub struct Redactor {
    terms: Vec<(Vec<char>, String, &'static str)>,
}

impl Redactor {
    #[must_use]
    pub fn new(identity: &Identity, current_employer: Option<&str>) -> Self {
        let employer = current_employer.map(company_core);
        let mut terms: Vec<_> = [
            (employer.as_deref(), EMPLOYER),
            (identity.last_name.as_deref(), LAST_NAME),
            (identity.first_name.as_deref(), FIRST_NAME),
        ]
        .into_iter()
        .filter_map(|(term, mark)| {
            let term = term?.trim();
            (term.chars().count() >= 2)
                .then(|| (term.chars().map(fold).collect(), term.to_owned(), mark))
        })
        .collect();
        // Le plus long d'abord, au cas où un nom en contient un autre.
        terms.sort_by_key(|(folded, ..): &(Vec<char>, _, _)| std::cmp::Reverse(folded.len()));
        Self { terms }
    }

    #[must_use]
    pub fn hide(&self, text: &str) -> String {
        let chars: Vec<char> = text.chars().collect();
        let folded: Vec<char> = chars.iter().copied().map(fold).collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        while let Some(&c) = chars.get(i) {
            let at_word = i == 0 || !chars.get(i - 1).is_some_and(|c| c.is_alphanumeric());
            // La majuscule évite de toucher « une vision claire » quand le prénom est Claire.
            let hit = (at_word && (c.is_uppercase() || c.is_ascii_digit()))
                .then(|| {
                    self.terms.iter().find(|(term, ..)| {
                        folded.get(i..i + term.len()) == Some(term.as_slice())
                            && !chars
                                .get(i + term.len())
                                .is_some_and(|c| c.is_alphanumeric())
                    })
                })
                .flatten();
            if let Some((term, _, mark)) = hit {
                out.push_str(mark);
                i += term.len();
            } else {
                out.push(c);
                i += 1;
            }
        }
        hide_contacts(&out)
    }

    #[must_use]
    pub fn reveal(&self, text: &str) -> String {
        self.terms
            .iter()
            .fold(text.to_owned(), |text, (_, term, mark)| {
                text.replace(mark, term)
            })
    }
}

/// Minuscule sans accent, sans changer le nombre de caractères.
fn fold(c: char) -> char {
    let mut simple = normalize(&c.to_string())
        .chars()
        .collect::<Vec<_>>()
        .into_iter();
    match (simple.next(), simple.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// Adresses e-mail, liens et numéros de téléphone.
fn hide_contacts(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for piece in text.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end();
        let lower = word.to_lowercase();
        let mark = if word.contains('@') && word.contains('.') {
            Some("[EMAIL]")
        } else if lower.contains("://") || lower.contains("www.") || lower.contains("linkedin.com")
        {
            Some("[LIEN]")
        } else {
            None
        };
        match mark {
            Some(mark) => {
                out.push_str(mark);
                out.push_str(piece.get(word.len()..).unwrap_or_default());
            }
            None => out.push_str(piece),
        }
    }
    hide_phones(&out)
}

fn hide_phones(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let starts = (c == '+' || c == '0' || c == '(')
            && (i == 0 || !chars.get(i - 1).is_some_and(char::is_ascii_alphanumeric));
        if starts && let Some(length) = phone_length(chars.get(i..).unwrap_or_default()) {
            out.push_str("[TELEPHONE]");
            i += length;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// Longueur du numéro au début de `chars`. Une suite de dates n'en est pas un.
fn phone_length(chars: &[char]) -> Option<usize> {
    let run = chars
        .iter()
        .take_while(|c| {
            c.is_ascii_digit() || matches!(c, ' ' | '.' | '-' | '(' | ')' | '+' | '\u{a0}')
        })
        .count();
    let raw: String = chars.iter().take(run).collect();
    let raw = raw.trim_end_matches(|c: char| !c.is_ascii_digit());
    let groups: Vec<&str> = raw
        .split(|c: char| !c.is_ascii_digit())
        .filter(|group| !group.is_empty())
        .collect();
    if raw.starts_with('+') || raw.starts_with("(+") {
        let digits: usize = groups.iter().map(|group| group.len()).sum();
        return (9..=15).contains(&digits).then(|| raw.chars().count());
    }
    let french = groups.first().is_some_and(|first| first.starts_with('0'))
        && (groups.iter().map(|g| g.len()).eq([10])
            || (groups.len() >= 5 && groups.iter().take(5).all(|group| group.len() == 2)));
    if !french {
        return None;
    }
    // Cinq groupes de deux chiffres, sans avaler le nombre qui suivrait.
    let mut digits = 0;
    chars
        .iter()
        .position(|c| {
            digits += usize::from(c.is_ascii_digit());
            digits == 10
        })
        .map(|last| last + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn redactor() -> Redactor {
        let identity = Identity {
            first_name: Some("Claire".into()),
            last_name: Some("Müller".into()),
            ..Identity::default()
        };
        Redactor::new(&identity, Some("Tissages Fictifs SAS"))
    }

    #[test]
    fn names_are_hidden_then_restored() {
        let hidden = redactor().hide("CLAIRE MULLER, chez Tissages Fictifs depuis 2019.");
        assert_eq!(hidden, "[PRENOM] [NOM], chez [EMPLOYEUR] depuis 2019.");
        assert_eq!(
            redactor().reveal(&hidden),
            "Claire Müller, chez Tissages Fictifs depuis 2019."
        );
    }

    #[test]
    fn ordinary_words_are_kept() {
        for text in [
            "Une vision claire",
            "Clairement",
            "Tissages de luxe",
            "03 2015 2018 et 06 2019",
        ] {
            assert_eq!(redactor().hide(text), text);
        }
    }

    #[test]
    fn contact_details_are_hidden() {
        for (raw, expected) in [
            ("claire.m@exemple.fr | Lyon", "[EMAIL] | Lyon"),
            ("Tél. 06 12 34 56 78, Lyon", "Tél. [TELEPHONE], Lyon"),
            ("0612345678", "[TELEPHONE]"),
            ("06.12.34.56.78 2019", "[TELEPHONE] 2019"),
            ("+33 6 12 34 56 78", "[TELEPHONE]"),
            ("www.linkedin.com/in/claire\nLyon", "[LIEN]\nLyon"),
        ] {
            assert_eq!(redactor().hide(raw), expected, "{raw}");
        }
    }

    proptest::proptest! {
        #[test]
        fn hiding_never_panics_and_never_leaks(before in ".{0,20}", after in ".{0,20}") {
            let hidden = redactor().hide(&format!("{before} Tissages Fictifs {after}"));
            proptest::prop_assert!(!hidden.contains("Tissages Fictifs"));
        }
    }
}
