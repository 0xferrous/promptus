use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROTOCOL_VERSION: u16 = 1;
pub const CORE_CATALOG: &str = "dev.ash.promptus/core/1";

pub type SurfaceId = String;
pub type ElementId = String;
pub type ActionId = String;
pub type StatePath = String;
pub type StateMap = BTreeMap<StatePath, Value>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello(Hello),
    PresentSurface {
        surface: SurfaceDocument,
    },
    DismissSurface {
        surface_id: SurfaceId,
        reason: DismissReason,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    HelloAck(HelloAck),
    SurfaceReady {
        surface_id: SurfaceId,
        revision: u64,
    },
    SurfaceResult(SurfaceResult),
    SurfaceDismissed {
        surface_id: SurfaceId,
        reason: DismissReason,
    },
    Error(ProtocolError),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hello {
    pub protocol_versions: Vec<u16>,
    #[serde(default)]
    pub catalog_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloAck {
    pub protocol_version: u16,
    pub catalog_ids: Vec<String>,
    pub features: RendererFeatures,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RendererFeatures {
    pub layer_shell: bool,
    pub normal_windows: bool,
    pub immutable_interactions: bool,
    pub mutable_status: bool,
    pub opaque_resource_handles: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtocolError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_id: Option<SurfaceId>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    UnsupportedVersion,
    UnsupportedCatalog,
    InvalidDocument,
    UnknownSurface,
    StaleRevision,
    ResourceLimit,
    RendererUnavailable,
    Internal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SurfaceDocument {
    pub protocol_version: u16,
    pub surface_id: SurfaceId,
    pub revision: u64,
    pub catalog_id: String,
    pub mode: SurfaceMode,
    pub presentation: Presentation,
    pub root: ElementId,
    pub elements: Vec<Element>,
    #[serde(default)]
    pub initial_state: StateMap,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deadline_unix_ms: Option<u64>,
}

impl SurfaceDocument {
    pub fn element(&self, id: &str) -> Option<&Element> {
        self.elements.iter().find(|element| element.id() == id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceMode {
    ImmutableInteraction,
    MutableStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Presentation {
    pub kind: PresentationKind,
    #[serde(default)]
    pub attention: Attention,
    #[serde(default)]
    pub placement: Placement,
    #[serde(default)]
    pub modality: Modality,
    #[serde(default)]
    pub layer_shell: LayerShellPreference,
    #[serde(default = "default_true")]
    pub dismissible: bool,
    #[serde(default = "default_width")]
    pub width: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trusted_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trusted_subtitle: Option<String>,
}

fn default_true() -> bool {
    true
}
fn default_width() -> u16 {
    560
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresentationKind {
    Dialog,
    Chooser,
    Progress,
    Notification,
    Indicator,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attention {
    Passive,
    #[default]
    Normal,
    Required,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    #[default]
    Center,
    Top,
    TopRight,
    Bottom,
    BottomRight,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Modality {
    #[default]
    Modeless,
    Blocking,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerShellPreference {
    Never,
    #[default]
    Prefer,
    Require,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    Authority,
    Requester,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeSeverity {
    Info,
    Success,
    Warning,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionRole {
    Cancel,
    Accept,
    Destructive,
    Secondary,
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextInputKind {
    ShortText,
    LongText,
    Integer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChoiceMode {
    Single,
    Multiple,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChoiceOption {
    pub value: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextConstraints {
    #[serde(default)]
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_integer: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_integer: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Condition {
    Equals { path: StatePath, value: Value },
    Present { path: StatePath },
    Not { condition: Box<Condition> },
    All { conditions: Vec<Condition> },
    Any { conditions: Vec<Condition> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Element {
    Stack {
        id: ElementId,
        children: Vec<ElementId>,
        #[serde(default = "default_gap")]
        gap: u8,
    },
    Inline {
        id: ElementId,
        children: Vec<ElementId>,
        #[serde(default = "default_gap")]
        gap: u8,
    },
    Group {
        id: ElementId,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        children: Vec<ElementId>,
    },
    Scroll {
        id: ElementId,
        child: ElementId,
        #[serde(default = "default_scroll_height")]
        max_height: u16,
    },
    Heading {
        id: ElementId,
        text: String,
        provenance: Provenance,
    },
    Text {
        id: ElementId,
        text: String,
        provenance: Provenance,
    },
    DefinitionList {
        id: ElementId,
        items: Vec<DefinitionItem>,
    },
    CodeBlock {
        id: ElementId,
        code: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        language: Option<String>,
    },
    Notice {
        id: ElementId,
        severity: NoticeSeverity,
        title: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        body: Option<String>,
        provenance: Provenance,
    },
    Divider {
        id: ElementId,
    },
    TextInput {
        id: ElementId,
        binding: StatePath,
        label: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
        kind: TextInputKind,
        constraints: TextConstraints,
        #[serde(skip_serializing_if = "Option::is_none")]
        visible_when: Option<Condition>,
    },
    Checkbox {
        id: ElementId,
        binding: StatePath,
        label: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        visible_when: Option<Condition>,
    },
    ChoiceGroup {
        id: ElementId,
        binding: StatePath,
        label: String,
        mode: ChoiceMode,
        options: Vec<ChoiceOption>,
        #[serde(skip_serializing_if = "Option::is_none")]
        visible_when: Option<Condition>,
    },
    ActionBar {
        id: ElementId,
        children: Vec<ElementId>,
    },
    Button {
        id: ElementId,
        label: String,
        action_id: ActionId,
        role: ActionRole,
        #[serde(default)]
        submit: Vec<StatePath>,
        #[serde(skip_serializing_if = "Option::is_none")]
        enabled_when: Option<Condition>,
    },
    ProgressBar {
        id: ElementId,
        #[serde(skip_serializing_if = "Option::is_none")]
        value: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Spinner {
        id: ElementId,
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Status {
        id: ElementId,
        severity: NoticeSeverity,
        text: String,
    },
    ResourceSummary {
        id: ElementId,
        name: String,
        kind: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}

fn default_gap() -> u8 {
    3
}
fn default_scroll_height() -> u16 {
    360
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefinitionItem {
    pub term: String,
    pub description: String,
    #[serde(default = "authority")]
    pub provenance: Provenance,
}
fn authority() -> Provenance {
    Provenance::Authority
}

impl Element {
    pub fn id(&self) -> &str {
        match self {
            Self::Stack { id, .. }
            | Self::Inline { id, .. }
            | Self::Group { id, .. }
            | Self::Scroll { id, .. }
            | Self::Heading { id, .. }
            | Self::Text { id, .. }
            | Self::DefinitionList { id, .. }
            | Self::CodeBlock { id, .. }
            | Self::Notice { id, .. }
            | Self::Divider { id }
            | Self::TextInput { id, .. }
            | Self::Checkbox { id, .. }
            | Self::ChoiceGroup { id, .. }
            | Self::ActionBar { id, .. }
            | Self::Button { id, .. }
            | Self::ProgressBar { id, .. }
            | Self::Spinner { id, .. }
            | Self::Status { id, .. }
            | Self::ResourceSummary { id, .. } => id,
        }
    }

    pub fn children(&self) -> &[ElementId] {
        match self {
            Self::Stack { children, .. }
            | Self::Inline { children, .. }
            | Self::Group { children, .. }
            | Self::ActionBar { children, .. } => children,
            Self::Scroll { child, .. } => std::slice::from_ref(child),
            _ => &[],
        }
    }

    pub fn binding(&self) -> Option<(&StatePath, FieldType)> {
        match self {
            Self::TextInput { binding, kind, .. } => Some((
                binding,
                match kind {
                    TextInputKind::Integer => FieldType::Integer,
                    _ => FieldType::String,
                },
            )),
            Self::Checkbox { binding, .. } => Some((binding, FieldType::Boolean)),
            Self::ChoiceGroup { binding, mode, .. } => Some((
                binding,
                match mode {
                    ChoiceMode::Single => FieldType::String,
                    ChoiceMode::Multiple => FieldType::StringArray,
                },
            )),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    String,
    Integer,
    Boolean,
    StringArray,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SurfaceResult {
    pub surface_id: SurfaceId,
    pub revision: u64,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Outcome {
    Submitted {
        action_id: ActionId,
        source_element_id: ElementId,
        values: StateMap,
        timestamp_unix_ms: u64,
    },
    Cancelled {
        reason: CancelReason,
    },
    TimedOut,
    RendererUnavailable,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CancelReason {
    User,
    WindowClosed,
    Replaced,
    BrokerDismissed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DismissReason {
    BrokerRequest,
    Superseded,
    Expired,
    Shutdown,
}
