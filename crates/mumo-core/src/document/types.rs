use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct DocumentRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl DocumentRect {
    pub(crate) fn right(self) -> f32 {
        self.x + self.width
    }
    pub(crate) fn bottom(self) -> f32 {
        self.y + self.height
    }
    pub(crate) fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }
    pub(crate) fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            width: self.right().max(other.right()) - x,
            height: self.bottom().max(other.bottom()) - y,
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct DocumentTypography {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
}

impl Default for DocumentTypography {
    fn default() -> Self {
        Self {
            family: "sans-serif".into(),
            weight: 400,
            italic: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DocumentBlock {
    pub source: String,
    pub translation: String,
    #[serde(flatten)]
    pub bounds: DocumentRect,
    pub size: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ink: Vec<DocumentRect>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typography: Option<DocumentTypography>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DocumentPage {
    pub blocks: Vec<DocumentBlock>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsupported: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentReply {
    #[serde(rename = "type")]
    pub kind: String,
    pub target: String,
    pub pages: Vec<DocumentPage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub untranslated_passages: Option<usize>,
}

impl DocumentReply {
    pub fn new(target: String, pages: Vec<DocumentPage>) -> Self {
        Self {
            kind: "document".into(),
            target,
            pages,
            untranslated_passages: None,
        }
    }
}
