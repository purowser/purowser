//! What Purowser does when an agent asks for something only the user may give (D-42): ask the user, allow it, or
//! refuse it. Each answer is the user's setting, kept in the profile's `agent-approvals.json`: written by the browser's
//! Settings and `pw approval`, overridden for a daemon's sessions by `purowserd --approval`. No protocol method writes
//! them, so agents never change them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "agent-approvals.json";
const VERSION: u32 = 1;
/// The host's (and the daemon's) flag: `--approval <name>=<answer>`, repeatable.
pub const FLAG: &str = "--approval";

/// The user's answer to a kind of request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// Put the question to the user (with no one to ask, what Purowser did before D-42).
    Ask,
    /// Go ahead without a question.
    Allow,
    /// Refuse it: `forbidden`.
    Refuse,
}

impl Answer {
    pub const ALL: [Answer; 3] = [Answer::Ask, Answer::Allow, Answer::Refuse];

    pub fn name(self) -> &'static str {
        match self {
            Answer::Ask => "ask",
            Answer::Allow => "allow",
            Answer::Refuse => "refuse",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.name() == s)
    }
}

/// A kind of request an agent puts to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Approval {
    /// A copy of the tab the user is looking at (`page.fork_request`).
    TabCopy,
    /// To work in the user's tab for a while (`page.access_request`).
    TabAccess,
    /// HTTPS decryption, the user's traffic included (`net.config` `decrypt`).
    Decrypt,
    /// Network contents of its own tabs (`net.config` `contents`).
    NetworkContents,
    /// To sign in with a shared sign-in or the user's (`act.fill_credential`, D-41).
    SignIn,
    /// To add or remove sign-ins in its own vault.
    OwnSignIns,
    /// To add or remove sign-ins in the agents' shared vault.
    SharedSignIns,
    /// The browser's site data (all cookies) as a blob (`session.export`).
    ExportData,
    /// To bring site data into the browser (`session.import`).
    ImportData,
    /// To type into a payment card field (number, security code, expiry) or a one-time code field. Not a question
    /// put to the user: `ask` and `refuse` both refuse it, `ask` telling the agent to have the user fill it in.
    CardAndCodeFields,
    /// To let a held send go (D-48, D-50): a post, a message, an order or a deletion the agent checked and confirmed.
    /// `ask` shows the user what goes and where first; with no one to ask, it is refused.
    Sends,
}

impl Approval {
    pub const ALL: [Approval; 11] = [
        Approval::TabCopy,
        Approval::TabAccess,
        Approval::Decrypt,
        Approval::NetworkContents,
        Approval::SignIn,
        Approval::OwnSignIns,
        Approval::SharedSignIns,
        Approval::ExportData,
        Approval::ImportData,
        Approval::CardAndCodeFields,
        Approval::Sends,
    ];

    /// Its name in the file, `pw approval` and `--approval`.
    pub fn name(self) -> &'static str {
        match self {
            Approval::TabCopy => "tab-copy",
            Approval::TabAccess => "tab-access",
            Approval::Decrypt => "decrypt",
            Approval::NetworkContents => "network-contents",
            Approval::SignIn => "sign-in",
            Approval::OwnSignIns => "own-sign-ins",
            Approval::SharedSignIns => "shared-sign-ins",
            Approval::ExportData => "export-data",
            Approval::ImportData => "import-data",
            Approval::CardAndCodeFields => "card-and-code-fields",
            Approval::Sends => "sends",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.name() == s)
    }

    /// The answer when the user set none: an agent's own sign-ins are its own; card and one-time code fields are the
    /// user's to fill; the rest are asked.
    pub fn default_answer(self) -> Answer {
        match self {
            Approval::OwnSignIns => Answer::Allow,
            Approval::CardAndCodeFields => Answer::Refuse,
            _ => Answer::Ask,
        }
    }
}

/// The user's answers, as the file keeps them: only the ones set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approvals {
    #[serde(default)]
    version: u32,
    /// By name. A name or value this build doesn't know is kept, and read as the default.
    #[serde(default)]
    answers: BTreeMap<String, String>,
}

impl Approvals {
    /// A damaged file reads as none set (for reading only: see [`Approvals::parse`]).
    pub fn from_json(bytes: &[u8]) -> Self {
        Self::parse(bytes).unwrap_or_default()
    }

    /// The answers a file holds, or why it can't be read. A write never replaces a file this refuses.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        serde_json::from_slice(bytes)
            .map_err(|e| format!("{FILE} is damaged ({e}); fix or remove it"))
    }

    pub fn to_json(&self) -> Vec<u8> {
        let mut v = self.clone();
        v.version = VERSION;
        serde_json::to_vec_pretty(&v).expect("serializes")
    }

    /// The answer set for `a`, if any.
    pub fn set_answer(&self, a: Approval) -> Option<Answer> {
        self.answers
            .get(a.name())
            .and_then(|v| Answer::from_name(v))
    }

    /// The answer for `a`: the one set, else its default.
    pub fn get(&self, a: Approval) -> Answer {
        self.set_answer(a).unwrap_or(a.default_answer())
    }

    /// Sets the answer for `a`; `None` goes back to the default.
    pub fn set(&mut self, a: Approval, answer: Option<Answer>) {
        match answer {
            Some(answer) => self.answers.insert(a.name().into(), answer.name().into()),
            None => self.answers.remove(a.name()),
        };
    }
}

/// `<name>=<answer>`, as `--approval` takes it.
pub fn parse_flag(s: &str) -> Result<(Approval, Answer), String> {
    let (name, answer) = s
        .split_once('=')
        .ok_or_else(|| format!("{FLAG} takes <name>=<ask|allow|refuse>, not {s:?}"))?;
    let a = Approval::from_name(name.trim()).ok_or_else(|| {
        format!(
            "no approval {name:?}; there are: {}",
            Approval::ALL.map(Approval::name).join(", ")
        )
    })?;
    let answer = Answer::from_name(answer.trim())
        .ok_or_else(|| format!("{FLAG} {name}= takes ask, allow or refuse, not {answer:?}"))?;
    Ok((a, answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_are_unique() {
        for a in Approval::ALL {
            assert_eq!(Approval::from_name(a.name()), Some(a));
        }
        let mut names: Vec<&str> = Approval::ALL.map(Approval::name).to_vec();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), Approval::ALL.len());
        for a in Answer::ALL {
            assert_eq!(Answer::from_name(a.name()), Some(a));
        }
    }

    #[test]
    fn only_own_sign_ins_are_allowed_and_card_fields_refused_by_default() {
        let none = Approvals::default();
        for a in Approval::ALL {
            let want = match a {
                Approval::OwnSignIns => Answer::Allow,
                Approval::CardAndCodeFields => Answer::Refuse,
                _ => Answer::Ask,
            };
            assert_eq!(none.get(a), want, "{}", a.name());
        }
    }

    #[test]
    fn set_answers_round_trip_and_unknown_ones_read_as_the_default() {
        let mut s = Approvals::default();
        s.set(Approval::ExportData, Some(Answer::Refuse));
        s.set(Approval::OwnSignIns, Some(Answer::Ask));
        let back = Approvals::from_json(&s.to_json());
        assert_eq!(back.get(Approval::ExportData), Answer::Refuse);
        assert_eq!(back.get(Approval::OwnSignIns), Answer::Ask);
        assert_eq!(back.set_answer(Approval::Decrypt), None);
        let mut again = back.clone();
        again.set(Approval::ExportData, None);
        assert_eq!(again.get(Approval::ExportData), Answer::Ask);
        let odd =
            Approvals::from_json(br#"{"answers": {"decrypt": "maybe", "later-kind": "allow"}}"#);
        assert_eq!(odd.get(Approval::Decrypt), Answer::Ask);
        assert!(
            String::from_utf8(odd.to_json())
                .unwrap()
                .contains("later-kind"),
            "kept"
        );
        assert!(Approvals::parse(b"{ damaged").is_err());
        assert_eq!(Approvals::from_json(b"{ damaged"), Approvals::default());
    }

    #[test]
    fn flags() {
        assert_eq!(
            parse_flag("export-data=refuse"),
            Ok((Approval::ExportData, Answer::Refuse))
        );
        assert!(parse_flag("export-data").is_err());
        assert!(parse_flag("nothing=allow").is_err());
        assert!(parse_flag("decrypt=maybe").is_err());
    }
}
