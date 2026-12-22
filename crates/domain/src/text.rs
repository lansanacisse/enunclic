//! Comparaison de textes français : casse, accents et ponctuation ignorés.

/// « Contrôleur·se de gestion (H/F) » devient « controleur se de gestion h f ».
#[must_use]
pub fn normalize(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars().flat_map(char::to_lowercase) {
        let folded = match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' => "a",
            'ç' => "c",
            'é' | 'è' | 'ê' | 'ë' => "e",
            'î' | 'ï' | 'í' => "i",
            'ô' | 'ö' | 'ó' | 'õ' => "o",
            'ù' | 'û' | 'ü' | 'ú' => "u",
            'ÿ' => "y",
            'ñ' => "n",
            'œ' => "oe",
            'æ' => "ae",
            c if c.is_alphanumeric() => {
                out.push(c);
                continue;
            }
            // Accent isolé, laissé par certains sites : la lettre de base suffit.
            '\u{300}'..='\u{36f}' => continue,
            _ => " ",
        };
        if folded != " " {
            out.push_str(folded);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Vrai si `needle` apparaît dans `haystack` en mots entiers. Les deux sont déjà normalisés.
#[must_use]
pub fn contains_words(haystack: &str, needle: &str) -> bool {
    !needle.is_empty() && format!(" {haystack} ").contains(&format!(" {needle} "))
}

const LEGAL_FORMS: [&str; 12] = [
    "sa", "sas", "sasu", "sarl", "eurl", "sca", "scop", "snc", "se", "groupe", "group", "ste",
];

/// Nom d'entreprise sans forme juridique : « Groupe Exemple S.A.S. » devient « exemple ».
#[must_use]
pub fn company_key(raw: &str) -> String {
    let normalized = normalize(&raw.replace('.', ""));
    let words: Vec<&str> = normalized
        .split(' ')
        .filter(|word| !LEGAL_FORMS.contains(word))
        .collect();
    // Une entreprise qui s'appelle vraiment « Groupe » garde son nom.
    if words.is_empty() {
        normalized
    } else {
        words.join(" ")
    }
}

/// Vrai si les deux noms désignent sans doute la même entreprise ou le même groupe.
/// Mieux vaut écarter une filiale de trop que montrer sa propre entreprise à un candidat discret.
#[must_use]
pub fn same_company(a: &str, b: &str) -> bool {
    let (a, b) = (company_key(a), company_key(b));
    a == b || (a.len() >= 3 && contains_words(&b, &a)) || (b.len() >= 3 && contains_words(&a, &b))
}

/// Nom sans forme juridique, mais avec sa casse et ses accents.
#[must_use]
pub fn company_core(raw: &str) -> String {
    let words: Vec<&str> = raw
        .split_whitespace()
        .filter(|word| !LEGAL_FORMS.contains(&normalize(&word.replace('.', "")).as_str()))
        .collect();
    if words.is_empty() {
        raw.trim().to_owned()
    } else {
        words.join(" ")
    }
}

const COMMON_WORDS: [&str; 16] = [
    "des", "les", "aux", "sur", "pour", "chez", "avec", "une", "par", "dans", "hf", "fh", "the",
    "and", "for", "son",
];
const STEM: usize = 6;

/// Débuts des mots utiles : « contrôleur » et « contrôleuse » donnent le même.
#[must_use]
pub fn stems(raw: &str) -> Vec<String> {
    normalize(raw)
        .split(' ')
        .filter(|word| word.chars().count() >= 2 && !COMMON_WORDS.contains(word))
        .filter(|word| !matches!(*word, "de" | "du" | "la" | "le" | "en" | "et" | "un" | "au"))
        .map(|word| word.chars().take(STEM).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn accents_and_punctuation_are_ignored() {
        assert_eq!(
            normalize("  Contrôleur·se de GESTION (H/F) "),
            "controleur se de gestion h f"
        );
        assert_eq!(normalize("Cœur e\u{301}te\u{301}"), "coeur ete");
    }

    #[test]
    fn companies_are_recognized_despite_their_form() {
        assert!(same_company("Exemple SA", "exemple"));
        assert!(same_company("Groupe Exemple", "EXEMPLE FRANCE S.A.S."));
        assert!(!same_company("Exemple", "Exemplaire"));
        assert!(
            !same_company("AB", "AB Conseil"),
            "un nom trop court ne suffit pas"
        );
        assert!(!same_company("Exemple", ""));
    }

    #[test]
    fn stems_join_feminine_and_masculine() {
        assert_eq!(
            stems("Contrôleuse de gestion"),
            stems("contrôleur de gestion")
        );
    }

    proptest! {
        #[test]
        fn normalizing_twice_changes_nothing(raw in ".*") {
            let once = normalize(&raw);
            prop_assert_eq!(normalize(&once), once);
        }
    }
}
