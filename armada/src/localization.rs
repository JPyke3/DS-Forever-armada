use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{LazyLock, OnceLock};

use regex::{Captures, Regex};

use crate::launch::Settings;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Choice {
    #[default]
    System,
    English,
    Spanish,
    French,
}

impl Choice {
    pub(crate) const OVERRIDES: [Self; 3] = [Self::English, Self::Spanish, Self::French];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::System => "System default",
            Self::English => "English",
            Self::Spanish => "Español",
            Self::French => "Français",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        match code {
            "en" => Some(Self::English),
            "es" => Some(Self::Spanish),
            "fr" => Some(Self::French),
            _ => None,
        }
    }

    pub(crate) fn saved() -> Self {
        Self::read(&Settings::config_dir().join("language"))
    }

    fn read(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|value| Self::from_code(value.trim()))
            .unwrap_or_default()
    }

    pub(crate) fn save(self) -> io::Result<()> {
        self.write(&Settings::config_dir().join("language"))
    }

    fn write(self, path: &Path) -> io::Result<()> {
        let code = match self {
            Self::System => {
                return match fs::remove_file(path) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                    result => result,
                };
            }
            Self::English => b"en\n",
            Self::Spanish => b"es\n",
            Self::French => b"fr\n",
        };
        let directory = path.parent().expect("language path has a directory");
        fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(code)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    fn resolve(self, locales: &str) -> Self {
        if self != Self::System {
            return self;
        }
        locales
            .split(':')
            .filter_map(|locale| locale.split(['-', '_', '.', '@']).next())
            .find_map(|code| Self::from_code(&code.to_ascii_lowercase()))
            .unwrap_or(Self::English)
    }
}

#[derive(Default)]
struct Catalog(HashMap<String, String>);

impl Catalog {
    fn for_language(language: Choice) -> Self {
        let source = match language {
            Choice::Spanish => include_str!("../assets/i18n/es.json"),
            Choice::French => include_str!("../assets/i18n/fr.json"),
            _ => return Self::default(),
        };
        Self(serde_json::from_str(source).expect("valid bundled language catalog"))
    }

    fn text<'a>(&'a self, caption: &'a str) -> &'a str {
        self.0.get(caption).map_or(caption, String::as_str)
    }
}

static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{([a-zA-Z_][a-zA-Z_0-9]*)\}").unwrap());

static ACTIVE: OnceLock<Catalog> = OnceLock::new();

pub(crate) fn init() {
    ACTIVE.get_or_init(|| {
        let locales = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(|key| std::env::var(key).ok())
            .find(|value| !value.is_empty())
            .unwrap_or_default();
        Catalog::for_language(Choice::saved().resolve(&locales))
    });
}

pub(crate) fn tr(caption: &str) -> &str {
    ACTIVE
        .get()
        .map_or(caption, |catalog| catalog.text(caption))
}

pub(crate) fn tr_format(caption: &str, values: &[(&str, &dyn fmt::Display)]) -> String {
    format_caption(tr(caption), values)
}

fn format_caption(template: &str, values: &[(&str, &dyn fmt::Display)]) -> String {
    PLACEHOLDER
        .replace_all(template, |found: &Captures<'_>| {
            values
                .iter()
                .find(|(name, _)| *name == &found[1])
                .map_or_else(|| found[0].to_owned(), |(_, value)| value.to_string())
        })
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_gtk_choices_and_uses_system_locale_when_cleared() {
        let profile = tempfile::tempdir().unwrap();
        let path = profile.path().join("ds-forever-armada/language");
        assert_eq!(
            Choice::read(&path).resolve("de_DE:fr_CA.UTF-8"),
            Choice::French
        );
        Choice::French.write(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "fr\n");
        assert_eq!(Choice::read(&path).resolve("es_ES"), Choice::French);
        fs::write(&path, " es\n").unwrap();
        assert_eq!(Choice::read(&path).resolve("fr_FR"), Choice::Spanish);
        Choice::English.write(&path).unwrap();
        assert_eq!(Choice::read(&path).resolve("fr"), Choice::English);
        Choice::System.write(&path).unwrap();
        Choice::System.write(&path).unwrap();
        assert!(!path.exists());
        assert_eq!(
            Choice::read(&path).resolve("ES-419@variant"),
            Choice::Spanish
        );
        fs::write(&path, [0xff]).unwrap();
        assert_eq!(Choice::read(&path).resolve("C"), Choice::English);
    }

    #[test]
    fn translates_captions_before_inserting_runtime_values() {
        let es = Catalog::for_language(Choice::Spanish);
        let fr = Catalog::for_language(Choice::French);
        assert_eq!(es.text("Back to Home"), "Volver al inicio");
        assert_eq!(fr.text("Back to Home"), "Retour à l’accueil");
        let game_name = "Settings {count}";
        assert_eq!(
            format_caption(
                es.text("An existing copy of {name} was kept."),
                &[("name", &game_name)]
            ),
            "Se conservó una copia existente de Settings {count}."
        );
        assert_eq!(fr.text("A missing caption"), "A missing caption");
    }

    fn captions(catalog: &Catalog) -> Vec<&str> {
        let mut captions: Vec<&str> = catalog.0.keys().map(String::as_str).collect();
        captions.sort_unstable();
        captions
    }

    fn placeholders(text: &str) -> Vec<&str> {
        let mut found: Vec<&str> = PLACEHOLDER
            .find_iter(text)
            .map(|found| found.as_str())
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    #[test]
    fn both_catalogs_translate_the_same_captions() {
        let es = Catalog::for_language(Choice::Spanish);
        let fr = Catalog::for_language(Choice::French);
        assert_eq!(captions(&es), captions(&fr));
        for catalog in [&es, &fr] {
            for (caption, translated) in &catalog.0 {
                assert!(!translated.trim().is_empty(), "blank caption {caption}");
            }
        }
        for caption in [
            "Collections",
            "Description",
            "Emotes",
            "Horde",
            "Tabard",
            "Talents",
            "Tank",
        ] {
            assert!(es.0.contains_key(caption), "Spanish lacks {caption}");
            assert!(fr.0.contains_key(caption), "French lacks {caption}");
        }
    }

    #[test]
    fn every_translation_keeps_the_placeholders_of_its_caption() {
        for catalog in [
            Catalog::for_language(Choice::Spanish),
            Catalog::for_language(Choice::French),
        ] {
            for (caption, translated) in &catalog.0 {
                assert!(!translated.contains("%s"), "unconverted %s in {caption}");
                assert_eq!(placeholders(caption), placeholders(translated), "{caption}");
            }
        }
    }

    #[test]
    fn translates_the_bottom_screen_settings_error_with_its_runtime_detail() {
        let es = Catalog::for_language(Choice::Spanish);
        let fr = Catalog::for_language(Choice::French);
        let error = "denied";
        let caption = "Could not read Bottom screen settings. {error}";
        assert_eq!(
            format_caption(es.text(caption), &[("error", &error)]),
            "No se pudieron leer los ajustes de la pantalla inferior. denied"
        );
        assert_eq!(
            format_caption(fr.text(caption), &[("error", &error)]),
            "Impossible de lire les paramètres de l’écran inférieur. denied"
        );
    }
}
