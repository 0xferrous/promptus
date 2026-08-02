use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use async_channel::Receiver;
use gpui::{
    AnyElement, App, Bounds, Context, FocusHandle, FontWeight, InteractiveElement, KeyDownEvent,
    MouseButton, SharedString, StatefulInteractiveElement, Task, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, div,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    point,
    prelude::*,
    px, rgb, rgba, size,
};
use promptus_core::{
    ActionRole, Attention, CancelReason, ChoiceMode, ClientMessage, Element, ElementId, ErrorCode,
    Limits, NoticeSeverity, Outcome, Placement, PresentationKind, ProtocolError, Provenance,
    ServerMessage, StateMap, SurfaceDocument, SurfaceMode, SurfaceResult, TextInputKind,
    evaluate_condition, validate_submitted_value, validate_surface,
};
use serde_json::{Value, json};

use crate::server::UiCommand;

pub struct Coordinator {
    windows: HashMap<String, (u64, SurfaceMode, WindowHandle<SurfaceView>)>,
}

impl Coordinator {
    pub fn empty() -> Self {
        Self {
            windows: HashMap::new(),
        }
    }

    pub fn new(receiver: Receiver<UiCommand>, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            while let Ok(command) = receiver.recv().await {
                let _ = this.update(cx, |this, cx| this.handle(command, cx));
            }
        })
        .detach();
        Self::empty()
    }

    fn handle(&mut self, command: UiCommand, cx: &mut Context<Self>) {
        match command.message {
            ClientMessage::PresentSurface { surface } => {
                self.present(surface, command.responses, cx)
            }
            ClientMessage::DismissSurface { surface_id, reason } => {
                if let Some((_, _, handle)) = self.windows.remove(&surface_id) {
                    let _ = handle.update(cx, |view, window, _| {
                        view.finished.store(true, Ordering::SeqCst);
                        window.remove_window();
                    });
                    let _ = command
                        .responses
                        .send(ServerMessage::SurfaceDismissed { surface_id, reason });
                } else {
                    let _ = command.responses.send(ServerMessage::Error(ProtocolError {
                        code: ErrorCode::UnknownSurface,
                        message: "surface does not exist".into(),
                        surface_id: Some(surface_id),
                    }));
                }
            }
            ClientMessage::Hello(_) => {}
        }
    }

    pub fn present_embedded(
        &mut self,
        surface: SurfaceDocument,
        responses: mpsc::Sender<ServerMessage>,
        cx: &mut Context<Self>,
    ) {
        self.present(surface, responses, cx);
    }

    fn present(
        &mut self,
        surface: SurfaceDocument,
        responses: mpsc::Sender<ServerMessage>,
        cx: &mut Context<Self>,
    ) {
        if let Err(errors) = validate_surface(&surface, &Limits::default()) {
            let _ = responses.send(ServerMessage::Error(ProtocolError {
                code: ErrorCode::InvalidDocument,
                message: errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; "),
                surface_id: Some(surface.surface_id),
            }));
            return;
        }

        if let Some((revision, existing_mode, handle)) =
            self.windows.get(&surface.surface_id).copied()
        {
            if surface.revision <= revision {
                let _ = responses.send(ServerMessage::Error(ProtocolError {
                    code: ErrorCode::StaleRevision,
                    message: format!("current revision is {revision}"),
                    surface_id: Some(surface.surface_id),
                }));
                return;
            }
            if surface.mode != existing_mode {
                let _ = responses.send(ServerMessage::Error(ProtocolError {
                    code: ErrorCode::InvalidDocument,
                    message: "surface mode cannot change across revisions".into(),
                    surface_id: Some(surface.surface_id),
                }));
                return;
            }
            if surface.mode == SurfaceMode::MutableStatus {
                let id = surface.surface_id.clone();
                let revision = surface.revision;
                if handle
                    .update(cx, |view, _, cx| view.replace(surface.clone(), cx))
                    .is_ok()
                {
                    self.windows
                        .insert(id.clone(), (revision, surface.mode, handle));
                    let _ = responses.send(ServerMessage::SurfaceReady {
                        surface_id: id,
                        revision,
                    });
                    return;
                }
            } else {
                let _ = responses.send(ServerMessage::Error(ProtocolError {
                    code: ErrorCode::InvalidDocument,
                    message: "immutable interactions cannot be updated".into(),
                    surface_id: Some(surface.surface_id),
                }));
                return;
            }
        }

        let id = surface.surface_id.clone();
        let revision = surface.revision;
        let options = window_options(&surface, cx, true);
        let preferred_surface = surface.clone();
        let preferred_view_tx = responses.clone();
        let preferred_close_tx = responses.clone();
        let preferred_close_id = id.clone();
        let preferred_finished = Arc::new(AtomicBool::new(false));
        let preferred_view_finished = preferred_finished.clone();
        let preferred_close_finished = preferred_finished.clone();
        let opened = cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| {
                SurfaceView::new(
                    preferred_surface,
                    preferred_view_tx,
                    preferred_view_finished,
                    window,
                    cx,
                )
            });
            window.on_window_should_close(cx, move |_, _| {
                if !preferred_close_finished.swap(true, Ordering::SeqCst) {
                    let _ = preferred_close_tx.send(ServerMessage::SurfaceResult(SurfaceResult {
                        surface_id: preferred_close_id.clone(),
                        revision,
                        outcome: Outcome::Cancelled {
                            reason: CancelReason::WindowClosed,
                        },
                    }));
                }
                true
            });
            view
        });

        let handle = match opened {
            Ok(handle) => handle,
            Err(error) => {
                if surface.presentation.layer_shell == promptus_core::LayerShellPreference::Require
                {
                    let _ = responses.send(ServerMessage::Error(ProtocolError {
                        code: ErrorCode::RendererUnavailable,
                        message: format!("required layer-shell surface is unavailable: {error:#}"),
                        surface_id: Some(id),
                    }));
                    return;
                }
                eprintln!(
                    "promptusd: preferred window failed ({error:#}), falling back to normal window"
                );
                let fallback_surface = surface.clone();
                let fallback_view_tx = responses.clone();
                let fallback_close_tx = responses.clone();
                let fallback_close_id = id.clone();
                let fallback_finished = Arc::new(AtomicBool::new(false));
                let fallback_view_finished = fallback_finished.clone();
                let fallback_close_finished = fallback_finished.clone();
                let fallback_options = window_options(&surface, cx, false);
                match cx.open_window(fallback_options, move |window, cx| {
                    let view = cx.new(|cx| {
                        SurfaceView::new(
                            fallback_surface,
                            fallback_view_tx,
                            fallback_view_finished,
                            window,
                            cx,
                        )
                    });
                    window.on_window_should_close(cx, move |_, _| {
                        if !fallback_close_finished.swap(true, Ordering::SeqCst) {
                            let _ = fallback_close_tx.send(ServerMessage::SurfaceResult(
                                SurfaceResult {
                                    surface_id: fallback_close_id.clone(),
                                    revision,
                                    outcome: Outcome::Cancelled {
                                        reason: CancelReason::WindowClosed,
                                    },
                                },
                            ));
                        }
                        true
                    });
                    view
                }) {
                    Ok(handle) => handle,
                    Err(error) => {
                        let _ = responses.send(ServerMessage::Error(ProtocolError {
                            code: ErrorCode::Internal,
                            message: format!("could not open a window: {error:#}"),
                            surface_id: Some(id),
                        }));
                        return;
                    }
                }
            }
        };
        self.windows.insert(id, (revision, surface.mode, handle));
    }
}

pub struct SurfaceView {
    surface: SurfaceDocument,
    state: StateMap,
    fields: HashMap<ElementId, FocusHandle>,
    errors: BTreeMap<String, String>,
    response: mpsc::Sender<ServerMessage>,
    pub finished: Arc<AtomicBool>,
    _deadline_task: Option<Task<()>>,
}

impl SurfaceView {
    fn new(
        surface: SurfaceDocument,
        response: mpsc::Sender<ServerMessage>,
        finished: Arc<AtomicBool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let fields = surface
            .elements
            .iter()
            .filter_map(|element| match element {
                Element::TextInput { id, .. } => {
                    Some((id.clone(), cx.focus_handle().tab_stop(true)))
                }
                _ => None,
            })
            .collect();
        let deadline_task = if surface.mode == SurfaceMode::ImmutableInteraction {
            surface.deadline_unix_ms.map(|deadline| {
                let delay = Duration::from_millis(deadline.saturating_sub(now_ms()));
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = this.update_in(cx, |this, window, _| {
                        if !this.finished.swap(true, Ordering::SeqCst) {
                            let _ =
                                this.response
                                    .send(ServerMessage::SurfaceResult(SurfaceResult {
                                        surface_id: this.surface.surface_id.clone(),
                                        revision: this.surface.revision,
                                        outcome: Outcome::TimedOut,
                                    }));
                            window.remove_window();
                        }
                    });
                })
            })
        } else {
            None
        };
        let _ = response.send(ServerMessage::SurfaceReady {
            surface_id: surface.surface_id.clone(),
            revision: surface.revision,
        });
        Self {
            state: surface.initial_state.clone(),
            surface,
            fields,
            errors: BTreeMap::new(),
            response,
            finished,
            _deadline_task: deadline_task,
        }
    }

    fn replace(&mut self, surface: SurfaceDocument, cx: &mut Context<Self>) {
        self.state = surface.initial_state.clone();
        self.surface = surface;
        self.errors.clear();
        cx.notify();
    }

    fn render_element(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(element) = self.surface.element(id).cloned() else {
            return div().child("Missing element").into_any_element();
        };
        match element {
            Element::Stack { children, gap, .. } => div()
                .flex()
                .flex_col()
                .gap(px(gap as f32 * 4.0))
                .children(children.iter().map(|id| self.render_element(id, cx)))
                .into_any_element(),
            Element::Inline { children, gap, .. } => div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(gap as f32 * 4.0))
                .children(children.iter().map(|id| self.render_element(id, cx)))
                .into_any_element(),
            Element::Group {
                title, children, ..
            } => {
                let mut group = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .border_1()
                    .border_color(rgb(0x334155))
                    .rounded_lg();
                if let Some(title) = title {
                    group = group.child(div().text_sm().font_weight(FontWeight::BOLD).child(title));
                }
                group
                    .children(children.iter().map(|id| self.render_element(id, cx)))
                    .into_any_element()
            }
            Element::Scroll {
                id,
                child,
                max_height,
            } => div()
                .id(id)
                .max_h(px(max_height as f32))
                .overflow_y_scroll()
                .child(self.render_element(&child, cx))
                .into_any_element(),
            Element::Heading {
                text, provenance, ..
            } => div()
                .text_size(px(22.))
                .font_weight(FontWeight::BOLD)
                .text_color(provenance_color(provenance))
                .child(text)
                .into_any_element(),
            Element::Text {
                text, provenance, ..
            } => div()
                .text_size(px(14.))
                .line_height(px(21.))
                .text_color(provenance_color(provenance))
                .child(text)
                .into_any_element(),
            Element::DefinitionList { items, .. } => div()
                .flex()
                .flex_col()
                .gap_2()
                .children(items.into_iter().map(|item| {
                    div()
                        .flex()
                        .gap_3()
                        .child(
                            div()
                                .w(px(140.))
                                .text_sm()
                                .text_color(rgb(0x94a3b8))
                                .child(item.term),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_sm()
                                .text_color(provenance_color(item.provenance))
                                .child(item.description),
                        )
                }))
                .into_any_element(),
            Element::CodeBlock { code, language, .. } => div()
                .p_3()
                .bg(rgb(0x0f172a))
                .border_1()
                .border_color(rgb(0x334155))
                .rounded_md()
                .font_family("monospace")
                .text_sm()
                .text_color(rgb(0xe2e8f0))
                .child(language.map(|v| format!("{v}\n")).unwrap_or_default() + &code)
                .into_any_element(),
            Element::Notice {
                severity,
                title,
                body,
                provenance,
                ..
            } => {
                let (bg, border) = severity_colors(severity);
                let mut notice = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .rounded_lg()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_color(provenance_color(provenance))
                            .child(title),
                    );
                if let Some(body) = body {
                    notice = notice.child(
                        div()
                            .text_sm()
                            .line_height(px(20.))
                            .text_color(provenance_color(provenance))
                            .child(body),
                    );
                }
                notice.into_any_element()
            }
            Element::Divider { .. } => div()
                .h(px(1.))
                .w_full()
                .bg(rgb(0x334155))
                .into_any_element(),
            input @ Element::TextInput { .. } => {
                let visible = match &input {
                    Element::TextInput { visible_when, .. } => visible_when
                        .as_ref()
                        .is_none_or(|condition| evaluate_condition(condition, &self.state)),
                    _ => unreachable!(),
                };
                if !visible {
                    return div().into_any_element();
                }
                self.render_text_input(input, cx)
            }
            Element::Checkbox {
                id,
                binding,
                label,
                description,
                visible_when,
            } => {
                if visible_when
                    .as_ref()
                    .is_some_and(|c| !evaluate_condition(c, &self.state))
                {
                    return div().into_any_element();
                }
                let checked = self
                    .state
                    .get(&binding)
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let path = binding.clone();
                let mut row = div()
                    .id(id)
                    .flex()
                    .gap_3()
                    .items_start()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.insert(path.clone(), Value::Bool(!checked));
                        this.errors.remove(&path);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .size(px(20.))
                            .mt_0p5()
                            .flex()
                            .items_center()
                            .justify_center()
                            .border_1()
                            .border_color(if checked {
                                rgb(0x60a5fa)
                            } else {
                                rgb(0x64748b)
                            })
                            .bg(if checked {
                                rgb(0x2563eb)
                            } else {
                                rgb(0x0f172a)
                            })
                            .rounded_sm()
                            .child(if checked { "✓" } else { "" }),
                    );
                let mut words = div().flex().flex_col().child(div().text_sm().child(label));
                if let Some(description) = description {
                    words =
                        words.child(div().text_xs().text_color(rgb(0x94a3b8)).child(description));
                }
                row = row.child(words);
                row.into_any_element()
            }
            Element::ChoiceGroup {
                id,
                binding,
                label,
                mode,
                options,
                visible_when,
            } => {
                if visible_when
                    .as_ref()
                    .is_some_and(|c| !evaluate_condition(c, &self.state))
                {
                    return div().into_any_element();
                }
                let mut group = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_sm().font_weight(FontWeight::BOLD).child(label));
                for option in options {
                    let selected = match mode {
                        ChoiceMode::Single => {
                            self.state.get(&binding).and_then(Value::as_str)
                                == Some(option.value.as_str())
                        }
                        ChoiceMode::Multiple => self
                            .state
                            .get(&binding)
                            .and_then(Value::as_array)
                            .is_some_and(|a| {
                                a.iter().any(|v| v.as_str() == Some(option.value.as_str()))
                            }),
                    };
                    let path = binding.clone();
                    let value = option.value.clone();
                    let option_id = format!("{id}:{}", option.value);
                    let mut option_row = div()
                        .id(option_id)
                        .flex()
                        .gap_3()
                        .items_start()
                        .p_2()
                        .rounded_md()
                        .cursor_pointer()
                        .when(selected, |d| d.bg(rgba(0x2563eb22)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            match mode {
                                ChoiceMode::Single => {
                                    this.state
                                        .insert(path.clone(), Value::String(value.clone()));
                                }
                                ChoiceMode::Multiple => {
                                    let mut values = this
                                        .state
                                        .get(&path)
                                        .and_then(Value::as_array)
                                        .cloned()
                                        .unwrap_or_default();
                                    if let Some(index) = values
                                        .iter()
                                        .position(|v| v.as_str() == Some(value.as_str()))
                                    {
                                        values.remove(index);
                                    } else {
                                        values.push(Value::String(value.clone()));
                                    }
                                    this.state.insert(path.clone(), Value::Array(values));
                                }
                            }
                            this.errors.remove(&path);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .size(px(18.))
                                .border_1()
                                .border_color(if selected {
                                    rgb(0x60a5fa)
                                } else {
                                    rgb(0x64748b)
                                })
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if selected { "●" } else { "" }),
                        );
                    let mut words = div()
                        .flex()
                        .flex_col()
                        .child(div().text_sm().child(option.label));
                    if let Some(description) = option.description {
                        words = words
                            .child(div().text_xs().text_color(rgb(0x94a3b8)).child(description));
                    }
                    option_row = option_row.child(words);
                    group = group.child(option_row);
                }
                group.into_any_element()
            }
            Element::ActionBar { mut children, .. } => {
                children.sort_by_key(|id| match self.surface.element(id) {
                    Some(Element::Button { role, .. }) => match role {
                        ActionRole::Cancel => 0,
                        ActionRole::Help => 1,
                        ActionRole::Secondary => 2,
                        ActionRole::Accept => 3,
                        ActionRole::Destructive => 4,
                    },
                    _ => 5,
                });
                div()
                    .flex()
                    .justify_end()
                    .gap_3()
                    .pt_3()
                    .children(children.iter().map(|id| self.render_element(id, cx)))
                    .into_any_element()
            }
            button @ Element::Button { .. } => self.render_button(button, cx),
            Element::ProgressBar { value, label, .. } => {
                let width = value.unwrap_or(0.25).clamp(0., 1.);
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when_some(label, |d, label| {
                        d.child(div().text_sm().text_color(rgb(0xcbd5e1)).child(label))
                    })
                    .child(
                        div()
                            .h(px(10.))
                            .w_full()
                            .bg(rgb(0x1e293b))
                            .rounded_full()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(width))
                                    .bg(rgb(0x3b82f6))
                                    .rounded_full(),
                            ),
                    )
                    .into_any_element()
            }
            Element::Spinner { label, .. } => div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .size(px(12.))
                        .rounded_full()
                        .border_2()
                        .border_color(rgb(0x60a5fa)),
                )
                .when_some(label, |d, label| d.child(div().text_sm().child(label)))
                .into_any_element(),
            Element::Status { severity, text, .. } => {
                let (_, color) = severity_colors(severity);
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_color(color)
                    .child(text)
                    .into_any_element()
            }
            Element::ResourceSummary {
                name, kind, detail, ..
            } if self.surface.presentation.kind == PresentationKind::Indicator => div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .bg(rgb(0x111827))
                .rounded_md()
                .child(div().text_sm().font_weight(FontWeight::BOLD).child(name))
                .child(div().text_xs().text_color(rgb(0x60a5fa)).child(kind))
                .when_some(detail, |d, detail| {
                    d.child(div().text_xs().text_color(rgb(0x94a3b8)).child(detail))
                })
                .into_any_element(),
            Element::ResourceSummary {
                name, kind, detail, ..
            } => div()
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .bg(rgb(0x111827))
                .rounded_lg()
                .child(div().font_weight(FontWeight::BOLD).child(name))
                .child(div().text_xs().text_color(rgb(0x60a5fa)).child(kind))
                .when_some(detail, |d, detail| {
                    d.child(div().text_xs().text_color(rgb(0x94a3b8)).child(detail))
                })
                .into_any_element(),
        }
    }

    fn render_text_input(&self, input: Element, cx: &mut Context<Self>) -> AnyElement {
        let Element::TextInput {
            id,
            binding,
            label,
            placeholder,
            kind,
            constraints,
            ..
        } = input
        else {
            unreachable!("render_text_input called with a non-text-input element")
        };
        let max_length = constraints.max_length.unwrap_or(match kind {
            TextInputKind::LongText => 16 * 1024,
            _ => 4096,
        });
        let value = self
            .state
            .get(&binding)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let focus = self
            .fields
            .get(&id)
            .cloned()
            .expect("validated text input has focus handle");
        let focus_click = focus.clone();
        let path = binding.clone();
        let display: SharedString = if value.is_empty() {
            placeholder.unwrap_or_default().into()
        } else {
            value.clone().into()
        };
        let has_value = !value.is_empty();
        let error = self.errors.get(&binding).cloned();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_sm().font_weight(FontWeight::BOLD).child(label))
            .child(
                div()
                    .track_focus(&focus)
                    .key_context("PromptusTextInput")
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        focus_click.focus(window, cx)
                    })
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                        let current = this
                            .state
                            .get(&path)
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let mut next = current.to_string();
                        match event.keystroke.key.as_str() {
                            "backspace" => {
                                next.pop();
                            }
                            "enter" if kind == TextInputKind::LongText => next.push('\n'),
                            _ if !event.keystroke.modifiers.control
                                && !event.keystroke.modifiers.platform =>
                            {
                                if let Some(chars) = &event.keystroke.key_char {
                                    next.push_str(chars);
                                }
                            }
                            _ => return,
                        }
                        if next.chars().count() > max_length {
                            return;
                        }
                        this.state.insert(path.clone(), Value::String(next));
                        this.errors.remove(&path);
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .min_h(px(if kind == TextInputKind::LongText {
                        96.
                    } else {
                        42.
                    }))
                    .p_3()
                    .bg(rgb(0x0f172a))
                    .border_1()
                    .border_color(rgb(0x475569))
                    .rounded_md()
                    .text_color(if has_value {
                        rgb(0xf8fafc)
                    } else {
                        rgb(0x64748b)
                    })
                    .child(display),
            )
            .when_some(error, |d, error| {
                d.child(div().text_xs().text_color(rgb(0xf87171)).child(error))
            })
            .into_any_element()
    }

    fn render_button(&self, button: Element, cx: &mut Context<Self>) -> AnyElement {
        let Element::Button {
            id,
            label,
            action_id,
            role,
            submit,
            enabled_when,
        } = button
        else {
            unreachable!("render_button called with a non-button element")
        };
        let enabled = enabled_when
            .as_ref()
            .is_none_or(|condition| evaluate_condition(condition, &self.state));
        let (bg, fg, border) = match role {
            ActionRole::Accept => (rgb(0x2563eb), rgb(0xffffff), rgb(0x3b82f6)),
            ActionRole::Destructive => (rgb(0xb91c1c), rgb(0xffffff), rgb(0xef4444)),
            ActionRole::Cancel => (rgb(0x1e293b), rgb(0xe2e8f0), rgb(0x475569)),
            _ => (rgb(0x0f172a), rgb(0xcbd5e1), rgb(0x334155)),
        };
        let mut button = div()
            .id(id.clone())
            .px_4()
            .py_2()
            .bg(bg)
            .text_color(fg)
            .border_1()
            .border_color(border)
            .rounded_md()
            .font_weight(FontWeight::BOLD)
            .when(enabled, |d| d.cursor_pointer())
            .when(!enabled, |d| d.opacity(0.45))
            .child(label);
        if enabled {
            button = button.on_click(cx.listener(move |this, _, window, cx| {
                this.activate(&id, &action_id, role, &submit, window, cx)
            }));
        }
        button.into_any_element()
    }

    fn activate(
        &mut self,
        source_id: &str,
        action_id: &str,
        role: ActionRole,
        submit: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.finished.load(Ordering::SeqCst) {
            return;
        }
        if role == ActionRole::Cancel {
            self.finished.store(true, Ordering::SeqCst);
            let _ = self
                .response
                .send(ServerMessage::SurfaceResult(SurfaceResult {
                    surface_id: self.surface.surface_id.clone(),
                    revision: self.surface.revision,
                    outcome: Outcome::Cancelled {
                        reason: CancelReason::User,
                    },
                }));
            window.remove_window();
            return;
        }
        self.errors.clear();
        let mut values = StateMap::new();
        for path in submit {
            if let Some(field) = self.surface.elements.iter().find(|element| {
                element
                    .binding()
                    .is_some_and(|(binding, _)| binding == path)
            }) {
                if !field_is_visible(field, &self.state) {
                    continue;
                }
                let value = self.state.get(path);
                if let Err(error) = validate_submitted_value(field, value) {
                    self.errors.insert(path.clone(), error);
                    continue;
                }
                if let Some(value) = value.cloned() {
                    let value = match field {
                        Element::TextInput {
                            kind: TextInputKind::Integer,
                            ..
                        } => value
                            .as_str()
                            .and_then(|v| v.parse::<i64>().ok())
                            .map(|v| json!(v))
                            .unwrap_or(value),
                        _ => value,
                    };
                    values.insert(path.clone(), value);
                }
            }
        }
        if !self.errors.is_empty() {
            cx.notify();
            return;
        }
        self.finished.store(true, Ordering::SeqCst);
        let _ = self
            .response
            .send(ServerMessage::SurfaceResult(SurfaceResult {
                surface_id: self.surface.surface_id.clone(),
                revision: self.surface.revision,
                outcome: Outcome::Submitted {
                    action_id: action_id.into(),
                    source_element_id: source_id.into(),
                    values,
                    timestamp_unix_ms: now_ms(),
                },
            }));
        window.remove_window();
    }
}

impl Render for SurfaceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self.surface.root.clone();
        let trusted_title = self
            .surface
            .presentation
            .trusted_title
            .clone()
            .unwrap_or_else(|| "Promptus".into());
        let trusted_subtitle = self.surface.presentation.trusted_subtitle.clone();
        div()
            .size_full()
            .bg(rgb(0x020617))
            .text_color(rgb(0xf8fafc))
            .font_family("sans-serif")
            .p_5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .pb_3()
                            .border_b_1()
                            .border_color(rgb(0x1e293b))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(0x93c5fd))
                                            .child(trusted_title),
                                    )
                                    .when_some(trusted_subtitle, |d, subtitle| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(0x94a3b8))
                                                .child(subtitle),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(rgb(0x172554))
                                    .text_xs()
                                    .text_color(rgb(0x93c5fd))
                                    .child("TRUSTED UI"),
                            ),
                    )
                    .child(self.render_element(&root, cx)),
            )
    }
}

fn window_options(surface: &SurfaceDocument, cx: &App, preferred: bool) -> WindowOptions {
    let width = px(surface.presentation.width as f32);
    let height = px(match surface.presentation.kind {
        PresentationKind::Notification => 220.,
        PresentationKind::Indicator => 260.,
        PresentationKind::Progress => 320.,
        _ => 620.,
    });
    let bounds = Bounds::centered(None, size(width, height), cx);
    let use_layer =
        preferred && surface.presentation.layer_shell != promptus_core::LayerShellPreference::Never;
    let kind = if use_layer {
        let (anchor, margin) = match surface.presentation.placement {
            Placement::Top => (Anchor::TOP, Some((px(20.), px(0.), px(0.), px(0.)))),
            Placement::TopRight => (
                Anchor::TOP | Anchor::RIGHT,
                Some((px(20.), px(20.), px(0.), px(0.))),
            ),
            Placement::Bottom => (Anchor::BOTTOM, Some((px(0.), px(0.), px(20.), px(0.)))),
            Placement::BottomRight => (
                Anchor::BOTTOM | Anchor::RIGHT,
                Some((px(0.), px(20.), px(20.), px(0.))),
            ),
            Placement::Center => (Anchor::empty(), None),
        };
        WindowKind::LayerShell(LayerShellOptions {
            namespace: "promptus".into(),
            layer: Layer::Overlay,
            anchor,
            margin,
            keyboard_interactivity: if surface.mode == SurfaceMode::ImmutableInteraction {
                KeyboardInteractivity::Exclusive
            } else {
                KeyboardInteractivity::None
            },
            ..Default::default()
        })
    } else if surface.presentation.attention == Attention::Required {
        WindowKind::PopUp
    } else {
        WindowKind::Normal
    };
    WindowOptions {
        titlebar: None,
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: if use_layer {
                point(px(0.), px(0.))
            } else {
                bounds.origin
            },
            size: bounds.size,
        })),
        app_id: Some("dev.ash.promptus".into()),
        window_background: WindowBackgroundAppearance::Opaque,
        kind,
        is_resizable: false,
        ..Default::default()
    }
}

fn field_is_visible(field: &Element, state: &StateMap) -> bool {
    let condition = match field {
        Element::TextInput { visible_when, .. }
        | Element::Checkbox { visible_when, .. }
        | Element::ChoiceGroup { visible_when, .. } => visible_when,
        _ => return true,
    };
    condition
        .as_ref()
        .is_none_or(|condition| evaluate_condition(condition, state))
}

fn provenance_color(provenance: Provenance) -> gpui::Rgba {
    match provenance {
        Provenance::Authority => rgb(0xf8fafc),
        Provenance::Requester => rgb(0xc4b5fd),
        Provenance::External => rgb(0xfbbf24),
    }
}

fn severity_colors(severity: NoticeSeverity) -> (gpui::Rgba, gpui::Rgba) {
    match severity {
        NoticeSeverity::Info => (rgba(0x1d4ed822), rgb(0x60a5fa)),
        NoticeSeverity::Success => (rgba(0x15803d22), rgb(0x4ade80)),
        NoticeSeverity::Warning => (rgba(0xa1620722), rgb(0xfbbf24)),
        NoticeSeverity::Danger => (rgba(0xb91c1c33), rgb(0xf87171)),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
