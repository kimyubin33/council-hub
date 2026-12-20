//! Data crossing the desktop notification bridge. Only the main view and
//! native queue know the destination. The overlay receives display text only.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Requested,
    Reminder,
    Approved,
    Rejected,
    Mention,
    Deadline,
    Original,
    Delegation,
    Summary,
}
impl Kind {
    pub fn category(self) -> &'static str {
        match self {
            Self::Requested | Self::Reminder => "requested",
            Self::Approved | Self::Rejected => "result",
            Self::Mention => "mention",
            Self::Deadline => "deadline",
            Self::Original => "original",
            Self::Delegation => "delegation",
            Self::Summary => "summary",
        }
    }
    pub fn priority(self) -> bool {
        matches!(self, Self::Requested | Self::Reminder | Self::Delegation)
    }
    pub fn face(self) -> &'static str {
        match self {
            Self::Approved => "joy",
            Self::Deadline | Self::Rejected | Self::Reminder => "urgent",
            _ => "normal",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Card {
    pub kind: Kind,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Item {
    pub key: String,
    pub card: Card,
    pub count: usize,
    // Latest mention sequence distinguishes new messages when some were read.
    pub latest: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Frame {
    pub id: u64,
    pub card: Card,
    pub mascot: bool,
    pub reduced: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Preferences {
    pub app: Vec<String>,
    pub quiet: Option<[u16; 2]>,
    pub mascot: bool,
    #[serde(default)]
    pub reduced: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            app: vec![],
            quiet: None,
            mascot: true,
            reduced: false,
        }
    }
}
impl Preferences {
    pub fn quiet_at(&self, minute: u16) -> bool {
        self.quiet.is_some_and(|[a, b]| {
            if a <= b {
                (a..b).contains(&minute)
            } else {
                minute >= a || minute < b
            }
        })
    }
    pub fn enabled(&self, k: Kind) -> bool {
        k.priority() || !self.app.iter().any(|c| c == k.category())
    }
}

#[derive(Default, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub session: u64,
    pub revision: u64,
    pub prefs: Option<Preferences>,
    pub inbox: Option<Vec<Item>>,
    pub rooms: Option<Vec<Item>>,
    pub work: Option<Vec<Item>>,
}
