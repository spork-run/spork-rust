// Generated from OpenAPI 0.8.0 (fcf704e4e868). Do not edit manually.

use serde::{Deserialize, Serialize};

pub const API_VERSION: &str = "0.8.0";
pub const DEFAULT_BASE_URL: &str = "https://api.spork.run";

pub mod endpoints {
    pub const BALANCE: &str = "/v1/balance";
    pub const ESTIMATE: &str = "/v1/estimate";
    pub const JOBS: &str = "/v1/jobs";
    pub const USAGE: &str = "/v1/usage";
    pub const BILLING_PACKS: &str = "/v1/billing/packs";
    pub const BG_REMOVE: &str = "/v1/bg-remove";
    pub const IMAGE: &str = "/v1/image";
    pub const PDF: &str = "/v1/pdf";
    pub const SCREENSHOT: &str = "/v1/screenshot";
    pub const MARKDOWN: &str = "/v1/markdown";
    pub const EXTRACT: &str = "/v1/extract";
    pub const TRANSCRIBE: &str = "/v1/transcribe";
    pub const IMAGE_GENERATE: &str = "/v1/image-generate";
    pub const WEBHOOK_SECRET: &str = "/v1/webhooks/secret";
    pub const WEBHOOK_SECRET_ROTATE: &str = "/v1/webhooks/secret/rotate";
    pub const WEBHOOK_TEST: &str = "/v1/webhooks/test";
    pub const WEBHOOK_DELIVERIES: &str = "/v1/webhooks/deliveries";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tool {
    #[serde(rename = "bg_remove")]
    BgRemove,
    #[serde(rename = "image_transform")]
    ImageTransform,
    #[serde(rename = "html_to_pdf")]
    HtmlToPdf,
    #[serde(rename = "screenshot")]
    Screenshot,
    #[serde(rename = "url_to_markdown")]
    UrlToMarkdown,
    #[serde(rename = "url_to_json")]
    UrlToJson,
    #[serde(rename = "transcribe")]
    Transcribe,
    #[serde(rename = "image_generate")]
    ImageGenerate,
}

impl Tool {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BgRemove => "bg_remove",
            Self::ImageTransform => "image_transform",
            Self::HtmlToPdf => "html_to_pdf",
            Self::Screenshot => "screenshot",
            Self::UrlToMarkdown => "url_to_markdown",
            Self::UrlToJson => "url_to_json",
            Self::Transcribe => "transcribe",
            Self::ImageGenerate => "image_generate",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobStatus {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "succeeded")]
    Succeeded,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "expired")]
    Expired,
}

impl JobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Expired => "expired",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FluxModel {
    #[serde(rename = "klein-4b")]
    Klein4b,
    #[serde(rename = "klein-9b")]
    Klein9b,
    #[serde(rename = "dev")]
    Dev,
}

impl FluxModel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Klein4b => "klein-4b",
            Self::Klein9b => "klein-9b",
            Self::Dev => "dev",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectRatio {
    #[serde(rename = "1:1")]
    Ratio1x1,
    #[serde(rename = "16:9")]
    Ratio16x9,
    #[serde(rename = "9:16")]
    Ratio9x16,
    #[serde(rename = "4:3")]
    Ratio4x3,
    #[serde(rename = "3:4")]
    Ratio3x4,
    #[serde(rename = "3:2")]
    Ratio3x2,
    #[serde(rename = "2:3")]
    Ratio2x3,
    #[serde(rename = "4:5")]
    Ratio4x5,
    #[serde(rename = "5:4")]
    Ratio5x4,
    #[serde(rename = "21:9")]
    Ratio21x9,
}

impl AspectRatio {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ratio1x1 => "1:1",
            Self::Ratio16x9 => "16:9",
            Self::Ratio9x16 => "9:16",
            Self::Ratio4x3 => "4:3",
            Self::Ratio3x4 => "3:4",
            Self::Ratio3x2 => "3:2",
            Self::Ratio2x3 => "2:3",
            Self::Ratio4x5 => "4:5",
            Self::Ratio5x4 => "5:4",
            Self::Ratio21x9 => "21:9",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageResolution {
    #[serde(rename = "standard")]
    Standard,
    #[serde(rename = "hd")]
    Hd,
}

impl ImageResolution {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Hd => "hd",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewportPreset {
    #[serde(rename = "desktop")]
    Desktop,
    #[serde(rename = "tablet")]
    Tablet,
    #[serde(rename = "mobile")]
    Mobile,
}

impl ViewportPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Tablet => "tablet",
            Self::Mobile => "mobile",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageFormat {
    #[serde(rename = "png")]
    Png,
    #[serde(rename = "jpeg")]
    Jpeg,
    #[serde(rename = "webp")]
    Webp,
    #[serde(rename = "avif")]
    Avif,
}

impl ImageFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Webp => "webp",
            Self::Avif => "avif",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScreenshotType {
    #[serde(rename = "png")]
    Png,
    #[serde(rename = "jpeg")]
    Jpeg,
    #[serde(rename = "webp")]
    Webp,
}

impl ScreenshotType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Webp => "webp",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FitMode {
    #[serde(rename = "scale-down")]
    ScaleDown,
    #[serde(rename = "contain")]
    Contain,
    #[serde(rename = "cover")]
    Cover,
    #[serde(rename = "crop")]
    Crop,
    #[serde(rename = "pad")]
    Pad,
    #[serde(rename = "scale-up")]
    ScaleUp,
}

impl FitMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ScaleDown => "scale-down",
            Self::Contain => "contain",
            Self::Cover => "cover",
            Self::Crop => "crop",
            Self::Pad => "pad",
            Self::ScaleUp => "scale-up",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WatermarkPosition {
    #[serde(rename = "top-left")]
    TopLeft,
    #[serde(rename = "top-right")]
    TopRight,
    #[serde(rename = "bottom-left")]
    BottomLeft,
    #[serde(rename = "bottom-right")]
    BottomRight,
    #[serde(rename = "center")]
    Center,
    #[serde(rename = "tile")]
    Tile,
}

impl WatermarkPosition {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TopLeft => "top-left",
            Self::TopRight => "top-right",
            Self::BottomLeft => "bottom-left",
            Self::BottomRight => "bottom-right",
            Self::Center => "center",
            Self::Tile => "tile",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitUntil {
    #[serde(rename = "load")]
    Load,
    #[serde(rename = "domcontentloaded")]
    Domcontentloaded,
    #[serde(rename = "networkidle0")]
    Networkidle0,
    #[serde(rename = "networkidle2")]
    Networkidle2,
}

impl WaitUntil {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Load => "load",
            Self::Domcontentloaded => "domcontentloaded",
            Self::Networkidle0 => "networkidle0",
            Self::Networkidle2 => "networkidle2",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaType {
    #[serde(rename = "screen")]
    Screen,
    #[serde(rename = "print")]
    Print,
}

impl MediaType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Screen => "screen",
            Self::Print => "print",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkdownSource {
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "page")]
    Page,
    #[serde(rename = "document")]
    Document,
}

impl MarkdownSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Page => "page",
            Self::Document => "document",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TranscribeTask {
    #[serde(rename = "transcribe")]
    Transcribe,
    #[serde(rename = "translate")]
    Translate,
}

impl TranscribeTask {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Transcribe => "transcribe",
            Self::Translate => "translate",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TranscribeTimestamps {
    #[serde(rename = "none")]
    None,
    #[serde(rename = "segment")]
    Segment,
    #[serde(rename = "word")]
    Word,
}

impl TranscribeTimestamps {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Segment => "segment",
            Self::Word => "word",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TranscribeFormat {
    #[serde(rename = "json")]
    Json,
    #[serde(rename = "text")]
    Text,
    #[serde(rename = "srt")]
    Srt,
    #[serde(rename = "vtt")]
    Vtt,
}

impl TranscribeFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Text => "text",
            Self::Srt => "srt",
            Self::Vtt => "vtt",
        }
    }
}
