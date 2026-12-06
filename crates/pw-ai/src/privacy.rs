//! Privacy modes (docs/AI.md §4): what may leave the machine.
//!
//! Pitwall has no server of its own. When a mode allows it, an AI request goes from this computer
//! straight to the AI provider the researcher configured, with the researcher's own API key; a
//! local model's requests never leave the machine. Nothing is uploaded anywhere else.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrivacyMode {
    /// Nothing; AI features are hidden.
    Off,
    /// Nothing leaves the machine; a local model handles what it can.
    LocalOnly,
    /// To your AI provider: your text, catalog metadata and aggregate statistics. No expressions.
    /// (Earlier versions called this "cloud: metadata"; the old name still reads.)
    #[default]
    #[serde(alias = "cloudMetadata")]
    ProviderMetadata,
    /// To your AI provider: the above plus expressions and summary PnL statistics.
    #[serde(alias = "cloudFull")]
    ProviderFull,
}

/// What a request contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exposure {
    /// Text you wrote, catalog metadata, aggregates.
    Metadata,
    /// Alpha expressions (yours or the campaign's candidates).
    Expressions,
}

impl PrivacyMode {
    pub fn allows(self, local_provider: bool, exposure: Exposure) -> bool {
        match self {
            PrivacyMode::Off => false,
            PrivacyMode::LocalOnly => local_provider,
            PrivacyMode::ProviderMetadata => local_provider || exposure == Exposure::Metadata,
            PrivacyMode::ProviderFull => true,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            PrivacyMode::Off => "off",
            PrivacyMode::LocalOnly => "localOnly",
            PrivacyMode::ProviderMetadata => "providerMetadata",
            PrivacyMode::ProviderFull => "providerFull",
        }
    }

    /// The name shown to people.
    pub fn label(self) -> &'static str {
        match self {
            PrivacyMode::Off => "Off",
            PrivacyMode::LocalOnly => "This computer only",
            PrivacyMode::ProviderMetadata => "AI provider: no expressions",
            PrivacyMode::ProviderFull => "AI provider: with expressions",
        }
    }

    /// Where data goes in this mode, in one sentence.
    pub fn explain(self) -> &'static str {
        match self {
            PrivacyMode::Off => "No AI: nothing is sent anywhere; the rule crew does every job.",
            PrivacyMode::LocalOnly => {
                "Only a model running on this computer (for example Ollama) is used; nothing leaves the machine."
            }
            PrivacyMode::ProviderMetadata => {
                "AI requests go straight from this computer to the AI provider you configured, with your own API key: your words, catalog descriptions and aggregate statistics, never alpha expressions."
            }
            PrivacyMode::ProviderFull => {
                "AI requests go straight from this computer to the AI provider you configured, with your own API key, including candidate expressions and summary statistics."
            }
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim() {
            "off" => PrivacyMode::Off,
            "localOnly" | "local" | "this-computer" => PrivacyMode::LocalOnly,
            "providerMetadata" | "provider-metadata" | "metadata" | "cloudMetadata" => {
                PrivacyMode::ProviderMetadata
            }
            "providerFull" | "provider-full" | "full" | "cloudFull" => PrivacyMode::ProviderFull,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_sends_only_what_it_promises() {
        use Exposure::*;
        use PrivacyMode::*;
        assert!(!Off.allows(true, Metadata));
        assert!(LocalOnly.allows(true, Expressions) && !LocalOnly.allows(false, Metadata));
        assert!(ProviderMetadata.allows(false, Metadata) && !ProviderMetadata.allows(false, Expressions));
        assert!(ProviderMetadata.allows(true, Expressions));
        assert!(ProviderFull.allows(false, Expressions));
        for m in [Off, LocalOnly, ProviderMetadata, ProviderFull] {
            assert_eq!(PrivacyMode::parse(m.as_str()), Some(m));
        }
        // Settings saved under the earlier names still read.
        let old: PrivacyMode = serde_json::from_str("\"cloudMetadata\"").unwrap();
        assert_eq!(old, ProviderMetadata);
        assert_eq!(PrivacyMode::parse("cloudFull"), Some(ProviderFull));
    }
}
