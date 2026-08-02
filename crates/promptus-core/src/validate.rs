use std::collections::{HashMap, HashSet};

use serde_json::Value;
use thiserror::Error;

use crate::protocol::*;

#[derive(Debug, Clone)]
pub struct Limits {
    pub max_elements: usize,
    pub max_depth: usize,
    pub max_children: usize,
    pub max_text_bytes: usize,
    pub max_total_text_bytes: usize,
    pub max_state_entries: usize,
    pub max_options: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_elements: 256,
            max_depth: 32,
            max_children: 64,
            max_text_bytes: 16 * 1024,
            max_total_text_bytes: 128 * 1024,
            max_state_entries: 128,
            max_options: 64,
        }
    }
}

#[derive(Debug, Clone, Error, PartialEq, Eq)]
#[error("{path}: {message}")]
pub struct ValidationError {
    pub path: String,
    pub message: String,
}

impl ValidationError {
    fn new(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}

pub fn validate_surface(
    surface: &SurfaceDocument,
    limits: &Limits,
) -> Result<(), Vec<ValidationError>> {
    let mut errors = Vec::new();

    if surface.protocol_version != PROTOCOL_VERSION {
        errors.push(ValidationError::new(
            "/protocol_version",
            format!("unsupported version {}", surface.protocol_version),
        ));
    }
    if surface.catalog_id != CORE_CATALOG {
        errors.push(ValidationError::new("/catalog_id", "unsupported catalog"));
    }
    validate_id(&surface.surface_id, "/surface_id", &mut errors);
    if surface.revision == 0 {
        errors.push(ValidationError::new(
            "/revision",
            "revision must be non-zero",
        ));
    }
    if !(320..=900).contains(&surface.presentation.width) {
        errors.push(ValidationError::new(
            "/presentation/width",
            "width must be between 320 and 900",
        ));
    }
    if surface.elements.len() > limits.max_elements {
        errors.push(ValidationError::new(
            "/elements",
            format!("more than {} elements", limits.max_elements),
        ));
    }
    if surface.initial_state.len() > limits.max_state_entries {
        errors.push(ValidationError::new(
            "/initial_state",
            format!("more than {} entries", limits.max_state_entries),
        ));
    }
    if serde_json::to_vec(&surface.initial_state)
        .is_ok_and(|state| state.len() > limits.max_total_text_bytes)
    {
        errors.push(ValidationError::new(
            "/initial_state",
            format!(
                "serialized state exceeds {} bytes",
                limits.max_total_text_bytes
            ),
        ));
    }

    let mut elements = HashMap::new();
    let mut total_text = 0usize;
    for (index, element) in surface.elements.iter().enumerate() {
        let path = format!("/elements/{index}");
        validate_id(element.id(), &format!("{path}/id"), &mut errors);
        if elements.insert(element.id(), element).is_some() {
            errors.push(ValidationError::new(
                format!("{path}/id"),
                "duplicate element ID",
            ));
        }
        if element.children().len() > limits.max_children {
            errors.push(ValidationError::new(
                format!("{path}/children"),
                format!("more than {} children", limits.max_children),
            ));
        }
        validate_element(element, &path, limits, &mut total_text, &mut errors);
    }
    if total_text > limits.max_total_text_bytes {
        errors.push(ValidationError::new(
            "/elements",
            format!("text budget exceeds {} bytes", limits.max_total_text_bytes),
        ));
    }

    if !elements.contains_key(surface.root.as_str()) {
        errors.push(ValidationError::new("/root", "root element does not exist"));
    }

    let mut parent_counts: HashMap<&str, usize> = HashMap::new();
    let mut parents: HashMap<&str, &Element> = HashMap::new();
    for (index, element) in surface.elements.iter().enumerate() {
        for child in element.children() {
            if !elements.contains_key(child.as_str()) {
                errors.push(ValidationError::new(
                    format!("/elements/{index}/children"),
                    format!("missing child '{child}'"),
                ));
            } else {
                *parent_counts.entry(child.as_str()).or_default() += 1;
                parents.insert(child.as_str(), element);
            }
        }
        if let Element::ActionBar { children, .. } = element {
            if children.is_empty() {
                errors.push(ValidationError::new(
                    format!("/elements/{index}/children"),
                    "action bars cannot be empty",
                ));
            }
            for child in children {
                if elements
                    .get(child.as_str())
                    .is_some_and(|element| !matches!(element, Element::Button { .. }))
                {
                    errors.push(ValidationError::new(
                        format!("/elements/{index}/children"),
                        format!("action bar child '{child}' is not a button"),
                    ));
                }
            }
        }
    }
    if parent_counts
        .get(surface.root.as_str())
        .copied()
        .unwrap_or(0)
        != 0
    {
        errors.push(ValidationError::new("/root", "root cannot have a parent"));
    }
    for id in elements.keys().copied().filter(|id| *id != surface.root) {
        match parent_counts.get(id).copied().unwrap_or(0) {
            1 => {}
            0 => {}
            count => errors.push(ValidationError::new(
                "/elements",
                format!("element '{id}' has {count} parents; v1 requires a tree"),
            )),
        }
    }
    for (index, element) in surface.elements.iter().enumerate() {
        if matches!(element, Element::Button { .. })
            && !parents
                .get(element.id())
                .is_some_and(|parent| matches!(parent, Element::ActionBar { .. }))
        {
            errors.push(ValidationError::new(
                format!("/elements/{index}"),
                "buttons must be direct children of an action bar",
            ));
        }
    }

    if elements.contains_key(surface.root.as_str()) {
        let mut visiting = HashSet::new();
        let mut visited = HashSet::new();
        walk_graph(
            &surface.root,
            0,
            &elements,
            limits,
            &mut visiting,
            &mut visited,
            &mut errors,
        );
        for id in elements.keys() {
            if !visited.contains(*id) {
                errors.push(ValidationError::new(
                    "/elements",
                    format!("element '{id}' is unreachable from root"),
                ));
            }
        }
    }

    let mut fields = HashMap::new();
    for (index, element) in surface.elements.iter().enumerate() {
        if let Some((binding, field_type)) = element.binding() {
            validate_state_path(binding, &format!("/elements/{index}/binding"), &mut errors);
            if fields.insert(binding.as_str(), field_type).is_some() {
                errors.push(ValidationError::new(
                    format!("/elements/{index}/binding"),
                    "multiple fields use the same binding",
                ));
            }
        }
    }

    for (path, value) in &surface.initial_state {
        validate_state_path(path, &format!("/initial_state/{path}"), &mut errors);
        match fields.get(path.as_str()) {
            Some(field_type) if !value_matches(value, *field_type) => {
                errors.push(ValidationError::new(
                    format!("/initial_state/{path}"),
                    format!("value does not match {field_type:?}"),
                ))
            }
            None => errors.push(ValidationError::new(
                format!("/initial_state/{path}"),
                "state path is not owned by a field",
            )),
            Some(_) => {
                if let Some(field) = surface.elements.iter().find(|element| {
                    element
                        .binding()
                        .is_some_and(|(binding, _)| binding == path)
                }) && !valid_initial_value(field, value)
                {
                    errors.push(ValidationError::new(
                        format!("/initial_state/{path}"),
                        "initial value is outside the field's allowed values",
                    ));
                }
            }
        }
    }

    let mut action_ids = HashSet::new();
    let mut has_cancel = false;
    let mut has_action = false;
    for (index, element) in surface.elements.iter().enumerate() {
        match element {
            Element::Button {
                action_id,
                role,
                submit,
                enabled_when,
                ..
            } => {
                has_action = true;
                validate_id(
                    action_id,
                    &format!("/elements/{index}/action_id"),
                    &mut errors,
                );
                if !action_ids.insert(action_id) {
                    errors.push(ValidationError::new(
                        format!("/elements/{index}/action_id"),
                        "duplicate action ID",
                    ));
                }
                has_cancel |= *role == ActionRole::Cancel;
                for path in submit {
                    if !fields.contains_key(path.as_str()) {
                        errors.push(ValidationError::new(
                            format!("/elements/{index}/submit"),
                            format!("unknown field path '{path}'"),
                        ));
                    }
                }
                if *role == ActionRole::Cancel && !submit.is_empty() {
                    errors.push(ValidationError::new(
                        format!("/elements/{index}/submit"),
                        "cancel actions cannot submit values",
                    ));
                }
                if let Some(condition) = enabled_when {
                    validate_condition(
                        condition,
                        &fields,
                        &format!("/elements/{index}/enabled_when"),
                        &mut errors,
                    );
                }
            }
            Element::TextInput { visible_when, .. }
            | Element::Checkbox { visible_when, .. }
            | Element::ChoiceGroup { visible_when, .. } => {
                if let Some(condition) = visible_when {
                    validate_condition(
                        condition,
                        &fields,
                        &format!("/elements/{index}/visible_when"),
                        &mut errors,
                    );
                }
            }
            _ => {}
        }
    }

    match surface.mode {
        SurfaceMode::ImmutableInteraction => {
            if !has_action {
                errors.push(ValidationError::new(
                    "/elements",
                    "an immutable interaction needs at least one action",
                ));
            }
            if surface.presentation.dismissible && !has_cancel {
                errors.push(ValidationError::new(
                    "/elements",
                    "a dismissible interaction needs an explicit cancel action",
                ));
            }
        }
        SurfaceMode::MutableStatus => {
            if has_action {
                errors.push(ValidationError::new(
                    "/elements",
                    "mutable status surfaces cannot contain actions",
                ));
            }
        }
    }

    for (index, element) in surface.elements.iter().enumerate() {
        if let Element::TextInput {
            binding,
            kind,
            constraints,
            ..
        } = element
        {
            if constraints.required && !surface.initial_state.contains_key(binding) {
                // Empty input is valid while editing; only submission is blocked. This is intentional.
            }
            if let (Some(min), Some(max)) = (constraints.min_length, constraints.max_length)
                && min > max
            {
                errors.push(ValidationError::new(
                    format!("/elements/{index}/constraints"),
                    "min_length exceeds max_length",
                ));
            }
            if constraints
                .max_length
                .is_some_and(|max| max > limits.max_text_bytes)
            {
                errors.push(ValidationError::new(
                    format!("/elements/{index}/constraints/max_length"),
                    format!("cannot exceed {}", limits.max_text_bytes),
                ));
            }
            if *kind != TextInputKind::Integer
                && (constraints.min_integer.is_some() || constraints.max_integer.is_some())
            {
                errors.push(ValidationError::new(
                    format!("/elements/{index}/constraints"),
                    "integer bounds require an integer input",
                ));
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn walk_graph<'a>(
    id: &'a str,
    depth: usize,
    elements: &HashMap<&'a str, &'a Element>,
    limits: &Limits,
    visiting: &mut HashSet<&'a str>,
    visited: &mut HashSet<&'a str>,
    errors: &mut Vec<ValidationError>,
) {
    if depth > limits.max_depth {
        errors.push(ValidationError::new(
            "/elements",
            format!("tree exceeds depth {} near '{id}'", limits.max_depth),
        ));
        return;
    }
    if visiting.contains(id) {
        errors.push(ValidationError::new(
            "/elements",
            format!("cycle detected at '{id}'"),
        ));
        return;
    }
    if visited.contains(id) {
        return;
    }
    let Some(element) = elements.get(id) else {
        return;
    };
    visiting.insert(id);
    for child in element.children() {
        walk_graph(
            child,
            depth + 1,
            elements,
            limits,
            visiting,
            visited,
            errors,
        );
    }
    visiting.remove(id);
    visited.insert(id);
}

fn validate_element(
    element: &Element,
    path: &str,
    limits: &Limits,
    total: &mut usize,
    errors: &mut Vec<ValidationError>,
) {
    match element {
        Element::Group {
            title: Some(title), ..
        } => validate_text("title", title, path, limits, total, errors),
        Element::Heading { text: v, .. }
        | Element::Text { text: v, .. }
        | Element::Status { text: v, .. } => validate_text("text", v, path, limits, total, errors),
        Element::DefinitionList { items, .. } => {
            for item in items {
                validate_text("items/term", &item.term, path, limits, total, errors);
                validate_text(
                    "items/description",
                    &item.description,
                    path,
                    limits,
                    total,
                    errors,
                );
            }
        }
        Element::CodeBlock { code, language, .. } => {
            validate_text("code", code, path, limits, total, errors);
            if let Some(v) = language {
                validate_text("language", v, path, limits, total, errors);
            }
        }
        Element::Notice { title, body, .. } => {
            validate_text("title", title, path, limits, total, errors);
            if let Some(v) = body {
                validate_text("body", v, path, limits, total, errors);
            }
        }
        Element::TextInput {
            label, placeholder, ..
        } => {
            validate_text("label", label, path, limits, total, errors);
            if let Some(v) = placeholder {
                validate_text("placeholder", v, path, limits, total, errors);
            }
        }
        Element::Checkbox {
            label, description, ..
        } => {
            validate_text("label", label, path, limits, total, errors);
            if let Some(v) = description {
                validate_text("description", v, path, limits, total, errors);
            }
        }
        Element::ChoiceGroup { label, options, .. } => {
            validate_text("label", label, path, limits, total, errors);
            if options.is_empty() || options.len() > limits.max_options {
                errors.push(ValidationError::new(
                    format!("{path}/options"),
                    format!("option count must be 1..={}", limits.max_options),
                ));
            }
            let mut values = HashSet::new();
            for option in options {
                validate_text("options/label", &option.label, path, limits, total, errors);
                if let Some(v) = &option.description {
                    validate_text("options/description", v, path, limits, total, errors);
                }
                if !values.insert(&option.value) {
                    errors.push(ValidationError::new(
                        format!("{path}/options"),
                        "duplicate option value",
                    ));
                }
            }
        }
        Element::Button { label, .. }
        | Element::Spinner {
            label: Some(label), ..
        }
        | Element::ProgressBar {
            label: Some(label), ..
        } => validate_text("label", label, path, limits, total, errors),
        Element::ResourceSummary {
            name, kind, detail, ..
        } => {
            validate_text("name", name, path, limits, total, errors);
            validate_text("kind", kind, path, limits, total, errors);
            if let Some(v) = detail {
                validate_text("detail", v, path, limits, total, errors);
            }
        }
        Element::ProgressBar {
            value: Some(value), ..
        } if !(0.0..=1.0).contains(value) => errors.push(ValidationError::new(
            format!("{path}/value"),
            "progress must be between 0 and 1",
        )),
        _ => {}
    }
}

fn validate_text(
    name: &str,
    value: &str,
    path: &str,
    limits: &Limits,
    total: &mut usize,
    errors: &mut Vec<ValidationError>,
) {
    *total += value.len();
    if value.len() > limits.max_text_bytes {
        errors.push(ValidationError::new(
            format!("{path}/{name}"),
            format!("text exceeds {} bytes", limits.max_text_bytes),
        ));
    }
}

fn validate_condition(
    condition: &Condition,
    fields: &HashMap<&str, FieldType>,
    path: &str,
    errors: &mut Vec<ValidationError>,
) {
    match condition {
        Condition::Equals {
            path: state_path,
            value,
        } => match fields.get(state_path.as_str()) {
            Some(field_type) if !value_matches(value, *field_type) => {
                errors.push(ValidationError::new(path, "condition value has wrong type"))
            }
            None => errors.push(ValidationError::new(
                path,
                format!("unknown field path '{state_path}'"),
            )),
            _ => {}
        },
        Condition::Present { path: state_path } => {
            if !fields.contains_key(state_path.as_str()) {
                errors.push(ValidationError::new(
                    path,
                    format!("unknown field path '{state_path}'"),
                ));
            }
        }
        Condition::Not { condition } => validate_condition(condition, fields, path, errors),
        Condition::All { conditions } | Condition::Any { conditions } => {
            if conditions.is_empty() {
                errors.push(ValidationError::new(path, "condition list cannot be empty"));
            }
            for condition in conditions {
                validate_condition(condition, fields, path, errors);
            }
        }
    }
}

pub fn evaluate_condition(condition: &Condition, state: &StateMap) -> bool {
    match condition {
        Condition::Equals { path, value } => state.get(path) == Some(value),
        Condition::Present { path } => state.get(path).is_some_and(|v| match v {
            Value::Null => false,
            Value::String(s) => !s.is_empty(),
            Value::Array(a) => !a.is_empty(),
            _ => true,
        }),
        Condition::Not { condition } => !evaluate_condition(condition, state),
        Condition::All { conditions } => conditions.iter().all(|c| evaluate_condition(c, state)),
        Condition::Any { conditions } => conditions.iter().any(|c| evaluate_condition(c, state)),
    }
}

pub fn validate_submitted_value(element: &Element, value: Option<&Value>) -> Result<(), String> {
    match element {
        Element::TextInput {
            kind, constraints, ..
        } => {
            let value = value.and_then(Value::as_str).unwrap_or_default();
            if constraints.required && value.trim().is_empty() {
                return Err("This field is required".into());
            }
            let length = value.chars().count();
            if constraints.min_length.is_some_and(|min| length < min) {
                return Err(format!(
                    "Enter at least {} characters",
                    constraints.min_length.unwrap()
                ));
            }
            if constraints.max_length.is_some_and(|max| length > max) {
                return Err(format!(
                    "Enter no more than {} characters",
                    constraints.max_length.unwrap()
                ));
            }
            if *kind == TextInputKind::Integer && !value.is_empty() {
                let integer: i64 = value
                    .parse()
                    .map_err(|_| "Enter a whole number".to_string())?;
                if constraints.min_integer.is_some_and(|min| integer < min) {
                    return Err(format!(
                        "Enter a value of at least {}",
                        constraints.min_integer.unwrap()
                    ));
                }
                if constraints.max_integer.is_some_and(|max| integer > max) {
                    return Err(format!(
                        "Enter a value no greater than {}",
                        constraints.max_integer.unwrap()
                    ));
                }
            }
            Ok(())
        }
        Element::Checkbox { .. } => {
            if value.is_none_or(Value::is_boolean) {
                Ok(())
            } else {
                Err("Invalid checkbox value".into())
            }
        }
        Element::ChoiceGroup { mode, options, .. } => {
            let allowed: HashSet<_> = options.iter().map(|o| o.value.as_str()).collect();
            match mode {
                ChoiceMode::Single => match value.and_then(Value::as_str) {
                    Some(v) if allowed.contains(v) => Ok(()),
                    _ => Err("Select an option".into()),
                },
                ChoiceMode::Multiple => match value.and_then(Value::as_array) {
                    Some(values)
                        if values
                            .iter()
                            .all(|v| v.as_str().is_some_and(|v| allowed.contains(v))) =>
                    {
                        Ok(())
                    }
                    _ => Err("Select valid options".into()),
                },
            }
        }
        _ => Ok(()),
    }
}

fn valid_initial_value(field: &Element, value: &Value) -> bool {
    match field {
        Element::ChoiceGroup { mode, options, .. } => {
            let allowed: HashSet<_> = options.iter().map(|option| option.value.as_str()).collect();
            match mode {
                ChoiceMode::Single => value.as_str().is_some_and(|value| allowed.contains(value)),
                ChoiceMode::Multiple => value.as_array().is_some_and(|values| {
                    values
                        .iter()
                        .all(|value| value.as_str().is_some_and(|value| allowed.contains(value)))
                }),
            }
        }
        Element::TextInput {
            kind: TextInputKind::Integer,
            ..
        } => {
            value.is_i64()
                || value
                    .as_str()
                    .is_some_and(|value| value.parse::<i64>().is_ok())
        }
        _ => true,
    }
}

fn value_matches(value: &Value, field_type: FieldType) -> bool {
    match field_type {
        FieldType::String => value.is_string(),
        FieldType::Integer => {
            value.is_i64() || value.as_str().is_some_and(|s| s.parse::<i64>().is_ok())
        }
        FieldType::Boolean => value.is_boolean(),
        FieldType::StringArray => value
            .as_array()
            .is_some_and(|values| values.iter().all(Value::is_string)),
    }
}

fn validate_id(id: &str, path: &str, errors: &mut Vec<ValidationError>) {
    let valid = !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':' | b'/'));
    if !valid {
        errors.push(ValidationError::new(
            path,
            "must be 1-80 ASCII identifier characters",
        ));
    }
}

fn validate_state_path(path: &str, error_path: &str, errors: &mut Vec<ValidationError>) {
    if !path.starts_with('/') || path.len() > 256 || path.contains("//") {
        errors.push(ValidationError::new(
            error_path,
            "must be a bounded absolute JSON Pointer",
        ));
    }
    for segment in path.split('/').skip(1) {
        let decoded = segment.replace("~1", "/").replace("~0", "~");
        if matches!(decoded.as_str(), "__proto__" | "prototype" | "constructor") {
            errors.push(ValidationError::new(
                error_path,
                "contains a forbidden path segment",
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal() -> SurfaceDocument {
        SurfaceDocument {
            protocol_version: PROTOCOL_VERSION,
            surface_id: "test".into(),
            revision: 1,
            catalog_id: CORE_CATALOG.into(),
            mode: SurfaceMode::ImmutableInteraction,
            presentation: Presentation {
                kind: PresentationKind::Dialog,
                attention: Attention::Normal,
                placement: Placement::Center,
                modality: Modality::Blocking,
                layer_shell: LayerShellPreference::Never,
                dismissible: true,
                width: 500,
                trusted_title: None,
                trusted_subtitle: None,
            },
            root: "root".into(),
            elements: vec![
                Element::Stack {
                    id: "root".into(),
                    children: vec!["actions".into()],
                    gap: 3,
                },
                Element::ActionBar {
                    id: "actions".into(),
                    children: vec!["cancel".into()],
                },
                Element::Button {
                    id: "cancel".into(),
                    label: "Cancel".into(),
                    action_id: "cancel".into(),
                    role: ActionRole::Cancel,
                    submit: vec![],
                    enabled_when: None,
                },
            ],
            initial_state: StateMap::new(),
            deadline_unix_ms: None,
        }
    }

    #[test]
    fn accepts_minimal_surface() {
        assert!(validate_surface(&minimal(), &Limits::default()).is_ok());
    }
    #[test]
    fn rejects_cycles() {
        let mut doc = minimal();
        doc.elements[1] = Element::ActionBar {
            id: "actions".into(),
            children: vec!["root".into(), "cancel".into()],
        };
        assert!(
            validate_surface(&doc, &Limits::default())
                .unwrap_err()
                .iter()
                .any(|e| e.message.contains("cycle"))
        );
    }
    #[test]
    fn cancellation_cannot_leak_values() {
        let mut doc = minimal();
        doc.elements.push(Element::TextInput {
            id: "name".into(),
            binding: "/name".into(),
            label: "Name".into(),
            placeholder: None,
            kind: TextInputKind::ShortText,
            constraints: TextConstraints {
                required: false,
                min_length: None,
                max_length: None,
                min_integer: None,
                max_integer: None,
            },
            visible_when: None,
        });
        if let Element::Stack { children, .. } = &mut doc.elements[0] {
            children.insert(0, "name".into());
        }
        if let Element::Button { submit, .. } = &mut doc.elements[2] {
            submit.push("/name".into());
        }
        assert!(validate_surface(&doc, &Limits::default()).is_err());
    }
}
