use crate::config::Settings;
use crate::theme::*;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::select::SelectGroup;
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    select::{SearchableVec, Select, SelectEvent, SelectState},
    slider::{Slider, SliderEvent, SliderState, SliderValue},
    text::{TextView, TextViewState},
    *,
};
use gpui_kit::component::{
    dialog::DialogId,
    menu::{DropdownMenu, PopupMenuItem},
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use paseo_native_client::{AttentionNotification, Command, ConnectionConfig, Snapshot, Worker};
use paseo_native_protocol::{Value, json, text};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};
mod choices;
mod chrome;
mod draft_persistence;
mod draft_state;
mod fork_benchmark;
mod fork_drafts_ui;
mod forks;
use choices::Choice;
mod compaction;
mod composer_action;
mod composer_controls;
mod composer_images;
mod conversation;
mod density;
mod navigation;
mod pinned_order;
mod provider_switch;
mod question_model;
mod questions_ui;
mod sidebar;
mod sidebar_actions;
mod transcript;
mod workspace_tabs;
use chrome::DialogKind;
mod chat_preferences;
mod chat_search;
mod composer_assist;
mod font_settings;
mod history_view;
mod layout_settings;
mod message_attachments;
mod settings;
mod theme_settings;
use conversation::{draft_key, load_drafts, share_base_for};
use settings::SettingsSection;

type Picker = Entity<SelectState<SearchableVec<Choice>>>;
type GroupPicker = Entity<SelectState<SearchableVec<SelectGroup<Choice>>>>;
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct QueuedComposerMessage {
    pub id: String,
    #[serde(default)]
    pub dispatch_unconfirmed: bool,
    #[serde(default)]
    pub prepared_images: Vec<paseo_native_client::uploads::UploadedAttachment>,
    pub text: String,
    pub images: Vec<paseo_native_client::images::ComposerImage>,
    pub attachments: Vec<paseo_native_client::uploads::UploadedAttachment>,
}
#[derive(Clone)]
pub(super) struct StagedProviderSwitch {
    pub provider: String,
    pub model: String,
    pub mode: String,
    pub thinking: String,
    pub options: serde_json::Map<String, Value>,
}
#[derive(Clone)]
pub(super) struct HoverSummaryCard {
    pub row_id: String,
    pub y: f32,
    pub title: String,
    pub status: String,
    pub branch: String,
    pub detail: String,
}
struct QuestionForm {
    id: String,
    agent_id: String,
    model: question_model::Model,
    inputs: Vec<Entity<InputState>>,
    _subscriptions: Vec<Subscription>,
}
struct OptimisticSend {
    id: String,
    agent_id: String,
    raw_body: String,
    pasted_texts: Vec<composer_assist::PastedText>,
    entry: Arc<paseo_native_protocol::TimelineEntry>,
}
pub struct Desktop {
    runtime: Arc<tokio::runtime::Runtime>,
    settings: Settings,
    font_inputs: [Entity<InputState>; 5],
    font_styles: font_settings::FontStyles,
    endpoint: Entity<InputState>,
    password: Entity<InputState>,
    composer: Entity<TextareaState>,
    workspace: Picker,
    new_workspace: Picker,
    provider: Picker,
    model: Picker,
    mode: Picker,
    thinking: Picker,
    current_model: Picker,
    current_mode: Picker,
    current_thinking: Picker,
    toolbar_model: GroupPicker,
    toolbar_mode: GroupPicker,
    toolbar_thinking: GroupPicker,
    model_picker_search: Entity<InputState>,
    chat_shortcut: Picker,
    chat_behavior: Picker,
    chat_display: Picker,
    detail_overrides: HashMap<String, bool>,
    expanded_turns: HashSet<String>,
    folded_turns: chat_preferences::FoldedTurns,
    compactions: compaction::Rows,
    todo_panel_open: bool,
    outline_requested: Option<(String, String, u64)>,
    outline_jump: Option<(String, u64)>,
    outline_viewport_start: usize,
    outline_hovered: Option<usize>,
    outline_scroll: ScrollHandle,
    reply_timings: HashMap<String, transcript::Timing>,
    search: Entity<InputState>,
    rename: Entity<InputState>,
    show_archived: bool,
    projects_open: HashSet<String>,
    new_workspace_hint: Option<String>,
    open_tabs: Vec<String>,
    closed_tabs: Vec<String>,
    auto_older_key: Option<(String, u64)>,
    chat_search: chat_search::ChatSearchState,
    queue_ready: std::collections::HashSet<String>,
    queue_flight: Option<(String, String)>,
    queue_preparing: Option<(String, String, String, String)>,
    chat_search_input: Entity<InputState>,
    markdown_stamps: HashMap<String, u64>,
    markdown_clock: u64,
    last_derived_at: Option<std::time::Instant>,
    last_derived_len: usize,
    last_derived_active: bool,
    pasted_texts: HashMap<String, Vec<composer_assist::PastedText>>,
    pasted_preview: Option<composer_assist::PastedText>,
    input_history: HashMap<String, Vec<String>>,
    recall_index: Option<usize>,
    recall_draft: String,
    commands_requested: Option<String>,
    files_requested: Option<String>,
    completion_index: usize,
    completion_dismissed: Option<composer_assist::CompletionTrigger>,
    pending_fork: Option<fork_drafts_ui::PendingFork>,
    fork_drafts: Vec<draft_state::ForkDraft>,
    fork_writer: Option<draft_persistence::Writer>,
    fork_test_root: Option<PathBuf>,
    active_fork_draft: Option<String>,
    draft_submitting: Option<String>,
    draft_restore_pending: bool,
    fork_menu: Option<String>,
    fork_prepare_task: Option<Task<()>>,
    fork_branch: Entity<InputState>,
    workspace_path: Entity<InputState>,
    project_path: Entity<InputState>,
    project_access: Entity<InputState>,
    adding_project: bool,
    search_visible: bool,
    sidebar_visible: bool,
    sidebar_resizing: bool,
    sidebar_name: Entity<InputState>,
    sidebar_rename: Option<sidebar_actions::RenameState>,
    sidebar_menu_open: Option<String>,
    sidebar_menu_generation: u64,
    sidebar_scroll: UniformListScrollHandle,
    pinned_drop_target: Option<(String, bool)>,
    pinned_drag_bounds: Option<Bounds<Pixels>>,
    pinned_scroll_task: Option<Task<()>>,
    project_drop_target: Option<(String, bool)>,
    project_drag_bounds: Option<Bounds<Pixels>>,
    project_scroll_task: Option<Task<()>>,
    sidebar_archive_target: Option<Value>,
    archive_result_sequence: u64,
    active_dialog: Option<(DialogId, DialogKind)>,
    creating: bool,
    notice: String,
    credential_endpoint: String,
    connected_password: Option<String>,
    draft_task: Option<Task<()>>,
    state: Snapshot,
    worker: Option<Worker>,
    observer: Option<Task<()>>,
    connection_generation: u64,
    _subscriptions: Vec<Subscription>,
    list: ListState,
    history_views: history_view::HistoryViews,
    markdown: HashMap<String, (String, Entity<TextViewState>)>,
    questions: Vec<QuestionForm>,
    responding: HashSet<String>,
    pending_send: Option<(String, String, String)>,
    optimistic_sends: Vec<OptimisticSend>,
    pending_stop: Option<(String, u64)>,
    drafts: HashMap<String, String>,
    images: HashMap<String, Vec<paseo_native_client::images::ComposerImage>>,
    attachments: HashMap<String, Vec<paseo_native_client::uploads::UploadedAttachment>>,
    uploads_pending: HashSet<String>,
    queued_messages: HashMap<String, Vec<QueuedComposerMessage>>,
    staged_provider_switch: Option<StagedProviderSwitch>,
    provider_controls_requested: Option<String>,
    model_picker_open: bool,
    model_picker_provider: String,
    image_preview: Option<PathBuf>,
    attention_notified: HashMap<String, i64>,
    hover_card: Option<HoverSummaryCard>,
    image_processing: Option<String>,
    image_task: Option<Task<()>>,
    notification_task: Option<Task<()>>,
    settings_page: bool,
    settings_section: SettingsSection,
    local_error: String,
    stress: bool,
    temporary_connection: bool,

    share_base: Entity<InputState>,
    share_link: Entity<InputState>,
    allow_collaboration: bool,
    background_slider: Entity<SliderState>,
    blur_slider: Entity<SliderState>,
    wallpaper: Option<std::path::PathBuf>,
    wallpaper_display: Option<std::path::PathBuf>,
    appearance_busy: bool,
    wallpaper_task: Option<Task<()>>,
    blur_task: Option<Task<()>>,
}
fn picker(window: &mut Window, cx: &mut Context<Desktop>) -> Picker {
    cx.new(|cx| {
        SelectState::new(SearchableVec::new(Vec::<Choice>::new()), None, window, cx)
            .searchable(true)
    })
}
fn chosen(picker: &Picker, cx: &App) -> String {
    picker
        .read(cx)
        .selected_value()
        .cloned()
        .unwrap_or_default()
}
fn workspace_label(w: &Value) -> String {
    let name = text(w, "name");
    let project = text(w, "projectDisplayName");
    let path = text(w, "workspaceDirectory");
    format!(
        "{} · {} · {}",
        project,
        if name.is_empty() { "工作区" } else { name },
        path
    )
}
impl Desktop {
    pub fn new(
        runtime: Arc<tokio::runtime::Runtime>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (mut settings, mut error) = match Settings::load() {
            Ok(s) => (s, String::new()),
            Err(e) => (Settings::default(), e.to_string()),
        };
        let args = std::env::args().collect::<Vec<_>>();
        let preview = args.iter().any(|a| a == "--preview");
        if preview {
            settings = Settings::default();
            error.clear();
        }
        let temporary_endpoint = args
            .iter()
            .position(|a| a == "--endpoint")
            .and_then(|i| args.get(i + 1))
            .cloned();
        if let Some(endpoint) = &temporary_endpoint {
            settings.endpoint = endpoint.clone();
        }
        let fork_test_root = fork_benchmark::root(&args, temporary_endpoint.as_deref());
        if fork_test_root.is_some() {
            settings = Settings {
                endpoint: temporary_endpoint.clone().unwrap(),
                ..Settings::default()
            };
            error.clear();
        }
        crate::theme::install(settings.appearance.theme, cx);
        crate::theme::apply_fonts(&settings.appearance.fonts, cx);
        let font_inputs = font_settings::create_inputs(&settings.appearance.fonts, window, cx);
        let font_styles = font_settings::FontStyles::new(&settings.appearance.fonts, cx);
        let password = match if preview {
            Ok(String::new())
        } else {
            settings.password()
        } {
            Ok(p) => p,
            Err(e) => {
                error = e.to_string();
                String::new()
            }
        };
        let endpoint =
            cx.new(|cx| InputState::new(window, cx).placeholder("ws://127.0.0.1:6768/ws"));
        endpoint.update(cx, |s, cx| {
            s.set_value(settings.endpoint.clone(), window, cx)
        });
        let password_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("daemon 密码（可留空）")
        });
        password_input.update(cx, |s, cx| s.set_value(password, window, cx));
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .submit_on_enter(
                    settings.send_shortcut() == Some(crate::config::SendShortcut::Enter),
                )
                .auto_grow(2, 7)
                .placeholder("描述你的任务，或继续这段对话…")
        });
        let fork_branch = cx.new(|cx| InputState::new(window, cx).placeholder("留空由主机生成"));
        let workspace_path =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入 daemon 所在主机的已有目录"));
        let sidebar_name = cx.new(|cx| InputState::new(window, cx).placeholder("会话名称"));
        let project_path =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入主机上的已有项目目录"));
        let project_access = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("项目要求时填写")
                .masked(true)
        });
        let workspace = picker(window, cx);
        let new_workspace = picker(window, cx);
        let share_base =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://分享服务地址"));
        if let Ok(base) = share_base_for(&settings) {
            share_base.update(cx, |s, cx| s.set_value(base, window, cx));
        }
        let share_link = cx.new(|cx| InputState::new(window, cx));
        let provider = picker(window, cx);
        let model = picker(window, cx);
        let mode = picker(window, cx);
        let thinking = picker(window, cx);
        let current_model = picker(window, cx);
        let current_mode = picker(window, cx);
        let current_thinking = picker(window, cx);
        let chat_shortcut = chat_preferences::settings_picker(
            &[
                ("ctrl-enter", "Ctrl+Enter"),
                ("enter", "Enter"),
                ("button", "仅按钮（旧设置）"),
            ],
            match settings.send_shortcut() {
                Some(crate::config::SendShortcut::Enter) => "enter",
                Some(_) => "ctrl-enter",
                None => "button",
            },
            window,
            cx,
        );
        let chat_behavior = chat_preferences::settings_picker(
            &[("queue", "排队"), ("steer", "引导"), ("interrupt", "中断")],
            match settings.chat.send_behavior {
                paseo_native_client::controller::SendBehavior::Queue => "queue",
                paseo_native_client::controller::SendBehavior::Steer => "steer",
                _ => "interrupt",
            },
            window,
            cx,
        );
        let chat_display = chat_preferences::settings_picker(
            &[
                ("full", "完整"),
                ("tools", "折叠工具调用"),
                ("turns", "折叠轮次"),
            ],
            match settings.chat.display {
                crate::config::ChatDisplay::Full => "full",
                crate::config::ChatDisplay::CollapseTurns => "turns",
                _ => "tools",
            },
            window,
            cx,
        );
        let group_picker = |window: &mut Window, cx: &mut Context<Desktop>| {
            cx.new(|cx| {
                SelectState::new(
                    SearchableVec::new(Vec::<SelectGroup<Choice>>::new()),
                    None,
                    window,
                    cx,
                )
                .searchable(true)
            })
        };
        let toolbar_model = group_picker(window, cx);
        let toolbar_mode = group_picker(window, cx);
        let toolbar_thinking = group_picker(window, cx);
        let model_picker_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索模型名称或 ID…"));
        let chat_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索当前会话…"));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索项目或会话…"));
        let rename = cx.new(|cx| InputState::new(window, cx).placeholder("会话名称"));
        let background_slider = cx.new(|cx| {
            let mut state = SliderState::new().min(20.).max(100.).step(1.);
            state.set_value(settings.appearance.background_opacity * 100., window, cx);
            state
        });
        let blur_slider = cx.new(|cx| {
            let mut state = SliderState::new().min(0.).max(20.).step(1.);
            state.set_value(settings.appearance.background_blur, window, cx);
            state
        });
        let wallpaper = settings
            .appearance
            .wallpaper
            .clone()
            .filter(|path| path.is_file());
        if settings.appearance.wallpaper.is_some() && wallpaper.is_none() {
            error = "已保存的壁纸文件不存在，请重新选择壁纸。".into();
        }
        let mut subscriptions = vec![
            cx.on_release(|this, cx| this.save_drafts(cx)),
            cx.subscribe_in(
                &endpoint,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let endpoint = this.endpoint.read(cx).value().trim().to_string();
                    if endpoint == this.credential_endpoint {
                        return;
                    }
                    this.credential_endpoint = endpoint.clone();
                    let settings = Settings {
                        endpoint,
                        ..this.settings.clone()
                    };
                    let password = if paseo_native_client::transport::validate_endpoint(
                        &settings.endpoint,
                        false,
                    )
                    .is_ok()
                    {
                        settings.password().unwrap_or_default()
                    } else {
                        String::new()
                    };
                    this.password
                        .update(cx, |s, cx| s.set_value(password, window, cx));
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &composer,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { secondary, shift } = event {
                        if !this.composer.read(cx).is_composing() {
                            if let Some((trigger, items)) = this.active_completions(cx) {
                                let idx = this.completion_index.min(items.len().saturating_sub(1));
                                if let Some(item) = items.get(idx) {
                                    this.accept_completion(&trigger, item, window, cx);
                                    return;
                                }
                            }
                            if let Some(behavior) = chat_preferences::key_action(
                                &this.settings,
                                *secondary,
                                *shift,
                                false,
                                transcript::is_active(&this.state),
                            ) {
                                this.send_with_behavior(behavior, window, cx);
                            }
                        }
                        return;
                    }
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    this.refresh_composer_completion(cx);
                    cx.notify();
                    this.draft_task = Some(cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(500))
                            .await;
                        let _ = this.update_in(cx, |this, _, cx| this.save_drafts(cx));
                    }));
                },
            ),
            cx.subscribe_in(
                &chat_search_input,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => {
                        this.update_chat_search_matches(true, cx);
                        cx.notify();
                    }
                    InputEvent::PressEnter { shift, .. } => {
                        this.step_chat_search(!*shift, cx);
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(&search, window, |_, _, _: &InputEvent, _, cx| cx.notify()),
            cx.subscribe_in(
                &model,
                window,
                |this, _, _: &SelectEvent<SearchableVec<Choice>>, window, cx| {
                    this.update_thinking(false, window, cx)
                },
            ),
            cx.subscribe_in(
                &current_model,
                window,
                |this, _, _: &SelectEvent<SearchableVec<Choice>>, window, cx| {
                    this.update_thinking(true, window, cx)
                },
            ),
            cx.subscribe_in(
                &background_slider,
                window,
                |this, _, event: &SliderEvent, _, cx| {
                    let (SliderEvent::Change(SliderValue::Single(value))
                    | SliderEvent::Release(SliderValue::Single(value))) = event
                    else {
                        return;
                    };
                    this.settings.appearance.background_opacity = *value / 100.;
                    this.apply_surface_translucency(cx);
                    if matches!(event, SliderEvent::Release(_)) {
                        this.save_appearance(cx);
                    }
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &blur_slider,
                window,
                |this, _, event: &SliderEvent, window, cx| {
                    let (SliderEvent::Change(SliderValue::Single(value))
                    | SliderEvent::Release(SliderValue::Single(value))) = event
                    else {
                        return;
                    };
                    this.settings.appearance.background_blur = value.round().clamp(0., 20.);
                    if matches!(event, SliderEvent::Release(_)) {
                        this.save_appearance(cx);
                        this.refresh_wallpaper_blur(window, cx);
                    }
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &workspace,
                window,
                |_, _, _: &SelectEvent<SearchableVec<Choice>>, _, cx| cx.notify(),
            ),
            cx.subscribe_in(
                &new_workspace,
                window,
                |this, _, _: &SelectEvent<SearchableVec<Choice>>, window, cx| {
                    let selected = chosen(&this.new_workspace, cx);
                    if let Some(w) = this
                        .state
                        .workspaces
                        .iter()
                        .find(|w| workspace_label(w) == selected)
                    {
                        this.dispatch(
                            Command::Providers(text(w, "workspaceDirectory").to_string()),
                            cx,
                        );
                    }
                    window.refresh();
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &provider,
                window,
                |this, _, _: &SelectEvent<SearchableVec<Choice>>, window, cx| {
                    if this.active_draft().is_some() {
                        let value = chosen(&this.provider, cx);
                        this.change_draft_provider(value, window, cx);
                        return;
                    }
                    this.update_models(window, cx);
                    cx.notify();
                },
            ),
        ];
        for control in [
            &provider,
            &model,
            &mode,
            &thinking,
            &current_model,
            &current_mode,
            &current_thinking,
        ] {
            subscriptions.push(cx.subscribe_in(
                control,
                window,
                |_, _, _: &SelectEvent<SearchableVec<Choice>>, window, cx| {
                    window.refresh();
                    cx.notify();
                },
            ));
        }
        for (control, field) in [
            (&toolbar_model, "model"),
            (&toolbar_mode, "mode"),
            (&toolbar_thinking, "thinking"),
        ] {
            subscriptions.push(cx.subscribe_in(
                control,
                window,
                move |this,
                      _,
                      event: &SelectEvent<SearchableVec<SelectGroup<Choice>>>,
                      window,
                      cx| {
                    let SelectEvent::Confirm(value) = event;
                    this.apply_toolbar_choice(field, value.clone().unwrap_or_default(), window, cx);
                },
            ));
        }
        subscriptions.push(cx.subscribe_in(
            &sidebar_name,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_sidebar_rename(cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &model_picker_search,
            window,
            |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        for (input, branch) in [(&workspace_path, false), (&fork_branch, true)] {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                move |this, _, event: &InputEvent, _, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let value = if branch {
                        this.fork_branch.read(cx).value().to_string()
                    } else {
                        this.workspace_path.read(cx).value().to_string()
                    };
                    if let Some(d) = this.active_draft_mut() {
                        if branch {
                            d.branch = value;
                        } else if d.path != value {
                            d.path = value;
                            d.worktree = false;
                        }
                    }
                    this.persist_fork_drafts();
                    cx.notify();
                },
            ));
        }
        for (control, field) in [
            (&chat_shortcut, "shortcut"),
            (&chat_behavior, "behavior"),
            (&chat_display, "display"),
        ] {
            subscriptions.push(cx.subscribe_in(
                control,
                window,
                move |this, _, event: &SelectEvent<SearchableVec<Choice>>, _, cx| {
                    let SelectEvent::Confirm(Some(value)) = event else {
                        return;
                    };
                    this.chat_setting_changed(field, value, cx);
                },
            ));
        }
        for (index, input) in font_inputs.iter().enumerate() {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                move |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } | InputEvent::Blur => {
                        this.commit_font_field(index, window, cx)
                    }
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ));
        }
        let list = history_view::list_state(cx);
        let mut this = Self {
            runtime,
            credential_endpoint: settings.endpoint.clone(),
            connected_password: None,
            open_tabs: settings.host().open_tabs,
            settings,
            font_inputs,
            font_styles,
            fork_branch,
            workspace_path,
            sidebar_name,
            sidebar_rename: None,
            sidebar_menu_open: None,
            sidebar_menu_generation: 0,
            sidebar_scroll: UniformListScrollHandle::default(),
            pinned_drop_target: None,
            pinned_drag_bounds: None,
            pinned_scroll_task: None,
            project_drop_target: None,
            project_drag_bounds: None,
            project_scroll_task: None,
            sidebar_archive_target: None,
            archive_result_sequence: 0,
            project_path,
            project_access,
            adding_project: false,
            search_visible: false,
            sidebar_visible: true,
            sidebar_resizing: false,
            pending_fork: None,
            fork_writer: None,
            fork_test_root,
            fork_drafts: if preview || temporary_endpoint.is_some() {
                Vec::new()
            } else {
                draft_state::load()
            },
            active_fork_draft: None,
            draft_submitting: None,
            draft_restore_pending: false,
            fork_menu: None,
            fork_prepare_task: None,
            endpoint,
            password: password_input,
            composer,
            workspace,
            new_workspace,
            provider,
            model,
            mode,
            thinking,
            current_model,
            current_mode,
            current_thinking,
            toolbar_model,
            toolbar_mode,
            toolbar_thinking,
            model_picker_search,
            chat_shortcut,
            chat_behavior,
            chat_display,
            detail_overrides: HashMap::new(),
            expanded_turns: HashSet::new(),
            folded_turns: Default::default(),
            compactions: Default::default(),
            todo_panel_open: false,
            outline_requested: None,
            outline_jump: None,
            outline_viewport_start: usize::MAX,
            outline_hovered: None,
            outline_scroll: ScrollHandle::default(),
            reply_timings: HashMap::new(),
            search,
            rename,
            show_archived: false,
            projects_open: HashSet::new(),
            new_workspace_hint: None,
            active_dialog: None,
            creating: false,
            notice: String::new(),
            draft_task: None,
            state: Snapshot::default(),
            worker: None,
            observer: None,
            connection_generation: 0,
            _subscriptions: subscriptions,
            list,
            history_views: Default::default(),
            markdown: HashMap::new(),
            markdown_stamps: HashMap::new(),
            markdown_clock: 0,
            last_derived_at: None,
            last_derived_len: 0,
            last_derived_active: false,
            closed_tabs: Vec::new(),
            auto_older_key: None,
            chat_search: chat_search::ChatSearchState::default(),
            queue_ready: Default::default(),
            queue_flight: None,
            queue_preparing: None,
            chat_search_input,
            pasted_texts: HashMap::new(),
            pasted_preview: None,
            input_history: HashMap::new(),
            recall_index: None,
            recall_draft: String::new(),
            commands_requested: None,
            files_requested: None,
            completion_index: 0,
            completion_dismissed: None,
            questions: Vec::new(),
            responding: HashSet::new(),
            pending_send: None,
            optimistic_sends: Vec::new(),
            pending_stop: None,
            images: if preview || temporary_endpoint.is_some() {
                HashMap::new()
            } else {
                composer_images::load()
            },
            attachments: if preview || temporary_endpoint.is_some() {
                HashMap::new()
            } else {
                composer_images::load_attachments()
            },
            uploads_pending: HashSet::new(),
            queued_messages: if preview || temporary_endpoint.is_some() {
                HashMap::new()
            } else {
                composer_images::load_queue()
            },
            staged_provider_switch: None,
            provider_controls_requested: None,
            model_picker_open: false,
            model_picker_provider: String::new(),
            image_preview: None,
            attention_notified: HashMap::new(),
            hover_card: None,
            image_processing: None,
            image_task: None,
            notification_task: None,
            drafts: if preview || temporary_endpoint.is_some() {
                HashMap::new()
            } else {
                load_drafts()
            },
            settings_page: true,
            settings_section: SettingsSection::Connection,
            local_error: error,
            stress: false,
            temporary_connection: temporary_endpoint.is_some() || preview,

            share_base,
            share_link,
            allow_collaboration: false,
            background_slider,
            blur_slider,
            wallpaper: wallpaper.clone(),
            wallpaper_display: wallpaper,
            appearance_busy: false,
            wallpaper_task: None,
            blur_task: None,
        };
        this.apply_window_background(window);
        this.apply_surface_translucency(cx);
        this.refresh_wallpaper_blur(window, cx);
        if preview {
            this.load_preview(window, cx);
        } else if std::env::args().any(|a| a == "--stress") {
            this.load_stress(cx);
        } else if this.temporary_connection || this.settings.auto_connect {
            this.settings_page = false;
            this.connect(window, cx);
        } // Offline UI benchmark, no daemon involved.
        this.notification_task = Some(cx.spawn_in(window, async move |this, cx| {
            let mut was_active = false;
            let mut last_elapsed_tick = std::time::Instant::now();
            let mut last_heartbeat = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(10))
                .unwrap_or_else(std::time::Instant::now);
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let activated = crate::notify::take_activated_agents();
                let should_tick_elapsed =
                    last_elapsed_tick.elapsed() >= std::time::Duration::from_secs(1);
                if should_tick_elapsed {
                    last_elapsed_tick = std::time::Instant::now();
                }
                let _ = this.update_in(cx, |this, window, cx| {
                    this.poll_fork_persistence(cx);
                    let active = window.is_window_active();
                    if active
                        && !was_active
                        && let Some(worker) = &this.worker
                    {
                        worker.ensure_connected();
                    }
                    was_active = active;
                    if should_tick_elapsed
                        && this.active_draft().is_none()
                        && transcript::is_active(&this.state)
                    {
                        cx.notify();
                    }
                });
                if !activated.is_empty() {
                    let _ = this.update_in(cx, |this, window, cx| {
                        for agent_id in activated {
                            window.activate_window();
                            this.settings_page = false;
                            if this.active_fork_draft.is_some() {
                                this.leave_fork_draft(window, cx);
                            }
                            if !agent_id.is_empty()
                                && this.state.agents.iter().any(|a| text(a, "id") == agent_id)
                            {
                                this.dispatch(Command::Open(agent_id), cx);
                            }
                            cx.notify();
                        }
                    });
                }
                if last_heartbeat.elapsed() >= std::time::Duration::from_secs(5) {
                    last_heartbeat = std::time::Instant::now();
                    let _ = this.update_in(cx, |this, window, cx| {
                        if this.state.ready {
                            this.dispatch(
                                Command::ClientHeartbeat {
                                    focused_agent_id: (!this.state.active_agent.is_empty())
                                        .then(|| this.state.active_agent.clone()),
                                    app_visible: window.is_window_active(),
                                    last_activity_at: chrono::Utc::now().to_rfc3339(),
                                },
                                cx,
                            );
                        }
                    });
                }
            }
        }));
        this.start_fork_benchmark(window, cx);
        this
    }
    fn apply_window_background(&self, window: &mut Window) {
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
    }
    fn apply_surface_translucency(&self, cx: &mut Context<Self>) {
        let alpha = self
            .settings
            .appearance
            .surface_overlay_opacity(self.wallpaper.is_some());
        crate::theme::apply_surface_translucency(self.settings.appearance.theme, alpha, cx);
    }
    fn refresh_wallpaper_blur(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.wallpaper.clone() else {
            self.wallpaper_display = None;
            self.blur_task = None;
            return;
        };
        let blur_px = self.settings.appearance.background_blur.round().clamp(0., 20.) as u32;
        if blur_px == 0 {
            self.wallpaper_display = Some(source);
            self.blur_task = None;
            cx.notify();
            return;
        }
        let Ok(directory) = Settings::wallpaper_dir() else {
            self.wallpaper_display = Some(source);
            return;
        };
        let expected_source = source.clone();
        self.blur_task = Some(cx.spawn_in(window, async move |this, cx| {
            let rendered = cx
                .background_executor()
                .spawn(async move {
                    paseo_native_client::appearance::render_blurred_wallpaper(
                        &source, blur_px, &directory,
                    )
                })
                .await;
            let _ = this.update_in(cx, move |this, _, cx| {
                let current_blur =
                    this.settings.appearance.background_blur.round().clamp(0., 20.) as u32;
                if this.wallpaper.as_ref() == Some(&expected_source) && current_blur == blur_px {
                    if let Ok(path) = rendered {
                        this.wallpaper_display = Some(path);
                        cx.notify();
                    }
                }
            });
        }));
    }
    fn save_appearance(&mut self, cx: &mut Context<Self>) -> bool {
        self.settings.appearance.normalize();
        if self.temporary_connection {
            cx.notify();
            return false;
        }
        match self.settings.save() {
            Ok(()) => {
                self.local_error.clear();
                self.notice = "设置已保存".into();
                cx.notify();
                true
            }
            Err(error) => {
                self.local_error = format!("外观已预览，但保存失败：{error}");
                cx.notify();
                false
            }
        }
    }
    fn choose_wallpaper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = match Settings::wallpaper_dir() {
            Ok(path) => path,
            Err(error) => {
                self.local_error = error.to_string();
                cx.notify();
                return;
            }
        };
        self.appearance_busy = true;
        self.local_error.clear();
        cx.notify();
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择壁纸（PNG、JPEG、WebP，最大 20 MB）".into()),
        });
        self.wallpaper_task = Some(cx.spawn_in(window, async move |this, cx| {
            let source = match prompt.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                _ => {
                    let _ = this.update_in(cx, |this, _, cx| {
                        this.appearance_busy = false;
                        this.local_error = "无法打开壁纸选择窗口".into();
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(source) = source else {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.appearance_busy = false;
                    cx.notify();
                });
                return;
            };
            let assets = directory.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    paseo_native_client::appearance::import_wallpaper(&source, &assets)
                })
                .await;
            let _ = this.update_in(cx, move |this, window, cx| {
                this.appearance_busy = false;
                match result {
                    Ok(path) => {
                        let old = this.settings.appearance.wallpaper.replace(path.clone());
                        this.wallpaper = Some(path.clone());
                        this.wallpaper_display = Some(path);
                        this.apply_surface_translucency(cx);
                        if this.save_appearance(cx)
                            && let Some(old) = old
                        {
                            paseo_native_client::appearance::remove_managed_wallpaper(
                                &old, &directory,
                            );
                        }
                        this.refresh_wallpaper_blur(window, cx);
                    }
                    Err(error) => this.local_error = error.to_string(),
                }
                cx.notify();
            });
        }));
    }
    fn remove_wallpaper(&mut self, cx: &mut Context<Self>) {
        let old = self.settings.appearance.wallpaper.take();
        self.wallpaper = None;
        self.wallpaper_display = None;
        self.blur_task = None;
        self.apply_surface_translucency(cx);
        if self.save_appearance(cx)
            && let (Some(path), Ok(directory)) = (old, Settings::wallpaper_dir())
        {
            paseo_native_client::appearance::remove_managed_wallpaper(&path, &directory);
        }
        cx.notify();
    }
    fn reset_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.settings.appearance.wallpaper.clone();
        self.settings.appearance = Default::default();
        crate::theme::install(self.settings.appearance.theme, cx);
        self.sync_font_inputs(window, cx);
        self.apply_font_settings(cx);
        self.wallpaper = None;
        self.wallpaper_display = None;
        self.blur_task = None;
        self.background_slider
            .update(cx, |s, cx| s.set_value(75., window, cx));
        self.blur_slider
            .update(cx, |s, cx| s.set_value(0., window, cx));
        self.apply_window_background(window);
        self.apply_surface_translucency(cx);
        if self.save_appearance(cx)
            && let (Some(path), Ok(directory)) = (old, Settings::wallpaper_dir())
        {
            paseo_native_client::appearance::remove_managed_wallpaper(&path, &directory);
        }
        cx.notify();
    }
    fn appearance_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let mut top = div().flex().flex_wrap().items_center().gap_4().py_4();
        if let Some(path) = &self.wallpaper {
            top = top.child(
                div()
                    .id("wallpaper-thumbnail")
                    .w(px(184.))
                    .h(px(104.))
                    .flex_none()
                    .relative()
                    .overflow_hidden()
                    .rounded_md()
                    .bg(rgb(colors.page))
                    .child(
                        img(path.clone())
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    ),
            );
        }
        top = top.child(
            div()
                .flex_1()
                .min_w(px(220.))
                .flex()
                .flex_col()
                .gap_2()
                .child(gpui_kit::component::label::Label::new(
                    if self.wallpaper.is_some() {
                        "已启用背景图片"
                    } else {
                        "自定义背景"
                    },
                ))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(colors.muted))
                        .child("支持 20 MB 以内的 PNG、JPEG 或 WebP，图片仅保存在当前设备。"),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            Button::new("choose-wallpaper")
                                .label(if self.appearance_busy {
                                    "正在读取…"
                                } else if self.wallpaper.is_some() {
                                    "更换图片"
                                } else {
                                    "选择图片"
                                })
                                .disabled(self.appearance_busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose_wallpaper(window, cx)
                                })),
                        )
                        .child(
                            Button::new("remove-wallpaper")
                                .label("移除")
                                .ghost()
                                .disabled(self.wallpaper.is_none() || self.appearance_busy)
                                .on_click(cx.listener(|this, _, _, cx| this.remove_wallpaper(cx))),
                        ),
                ),
        );
        let panel = div()
            .px_4()
            .rounded_lg()
            .bg(rgb(colors.surface).alpha(0.94))
            .border_1()
            .border_color(rgb(colors.border).alpha(0.75))
            .flex()
            .flex_col()
            .child(top);
        let background = panel
            .child(settings::setting_row(
                colors,
                "背景透明度",
                &format!(
                    "调整背景图片在界面后的显示强度（20–100%）· 当前 {:.0}%",
                    self.settings.appearance.background_opacity * 100.
                ),
                Slider::new(&self.background_slider)
                    .w(px(220.))
                    .disabled(self.wallpaper.is_none()),
            ))
            .child(settings::setting_row(
                colors,
                "背景模糊",
                &format!(
                    "柔化界面后的背景图片（0–20 px）· 当前 {:.0} px",
                    self.settings.appearance.background_blur
                ),
                Slider::new(&self.blur_slider)
                    .w(px(220.))
                    .disabled(self.wallpaper.is_none()),
            ))
            .child(
                    div()
                        .pt_5()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .text_xs()
                                .text_color(rgb(colors.muted))
                                .child("支持 PNG、JPEG、WebP，最大 20 MB。图片仅保存在本机。"),
                        )
                        .child(
                            Button::new("reset-appearance")
                                .label("恢复默认")
                                .ghost()
                                .disabled(self.appearance_busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.reset_appearance(window, cx)
                                })),
                        ),
                )
                .into_any_element();
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(self.theme_settings_view(cx))
            .child(self.font_settings_view(cx))
            .child(self.layout_settings_view(cx))
            .child(div().font_weight(FontWeight::MEDIUM).child("背景"))
            .child(background)
            .into_any_element()
    }
    fn save_settings_async(&self) {
        if self.temporary_connection {
            return;
        }
        let settings = self.settings.clone();
        self.runtime.spawn_blocking(move || {
            let _ = settings.save();
        });
    }
    fn sync_open_tabs(&self) {
        if let Some(worker) = &self.worker {
            let _ = worker
                .commands
                .try_send(Command::OpenTabs(self.open_tabs.clone()));
        }
    }
    fn dispatch(&mut self, command: Command, cx: &mut Context<Self>) {
        if matches!(command, Command::Open(_) | Command::CloseView)
            && self.active_fork_draft.is_some()
        {
            self.stash_fork_editor(cx);
            self.active_fork_draft = None;
            self.draft_restore_pending = true;
            self.persist_fork_drafts();
        }
        let priority = matches!(command, Command::Stop(_) | Command::Permission { .. });
        let sharing = matches!(command, Command::Share { .. });
        let cancel_share = matches!(command, Command::CancelShare);
        let sending = matches!(
            command,
            Command::Send { .. } | Command::ProviderSwitch { .. }
        );
        let background_read = matches!(
            command,
            Command::Outline
                | Command::RefreshUsage
                | Command::OpenTabs(_)
                | Command::Providers(_)
                | Command::ProviderControls { .. }
                | Command::ListCommands { .. }
                | Command::ListFiles { .. }
                | Command::ClientHeartbeat { .. }
                | Command::PrepareFork { .. }
        );
        if let Command::Open(id) = command {
            if !self.state.ready || self.state.busy {
                return;
            }
            if let Some(views) = self.worker.as_ref().map(|worker| worker.views.clone()) {
                if workspace_tabs::explicitly_open(self.settings.host_mut(), &id) {
                    self.save_settings_async();
                }
                views.send_replace(Some(id));
                self.state.view_loading = true;
                self.local_error.clear();
            }
            cx.notify();
            return;
        }
        if !self.state.ready
            || (!priority && !cancel_share && !background_read && !sending && self.state.busy)
            || (sharing && self.state.share_busy)
        {
            return;
        }
        if let Some(worker) = &self.worker {
            let sender = if priority {
                &worker.priority
            } else {
                &worker.commands
            };
            if let Err(e) = sender.try_send(command) {
                self.local_error = format!("操作未发送：{e}");
            } else {
                if sharing {
                    self.state.share_busy = true;
                } else if !priority && !cancel_share && !background_read && !sending {
                    self.state.busy = true;
                }
                self.local_error.clear();
            }
        }
        cx.notify();
    }
    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let endpoint = self.endpoint.read(cx).value().to_string();
        let password = self.password.read(cx).value().to_string();
        self.stash_draft(cx);
        self.save_drafts(cx);
        self.active_fork_draft = None;
        self.pending_fork = None;
        self.sidebar_rename = None;
        self.sidebar_menu_open = None;
        self.pending_stop = None;
        self.pinned_drop_target = None;
        self.pinned_drag_bounds = None;
        self.pinned_scroll_task = None;
        self.project_drop_target = None;
        self.project_drag_bounds = None;
        self.project_scroll_task = None;
        self.sidebar_scroll = UniformListScrollHandle::default();
        self.sidebar_archive_target = None;
        self.archive_result_sequence = 0;
        self.fork_menu = None;
        self.fork_prepare_task = None;
        self.history_views.clear();
        self.outline_requested = None;
        self.outline_jump = None;
        self.outline_hovered = None;
        self.outline_scroll = ScrollHandle::default();
        self.provider_controls_requested = None;
        self.commands_requested = None;
        self.files_requested = None;
        self.completion_dismissed = None;
        self.auto_older_key = None;
        self.recall_index = None;
        self.recall_draft.clear();
        let mut settings = Settings {
            endpoint: endpoint.trim().into(),
            ..self.settings.clone()
        };
        if settings.endpoint == self.settings.endpoint {
            settings.host_mut().share_base = self.share_base.read(cx).value().trim().to_string();
        }
        let unchanged = settings.endpoint == self.settings.endpoint
            && self.worker.is_some()
            && self.state.ready
            && self.connected_password.as_deref() == Some(password.as_str());
        let result = paseo_native_client::transport::validate_endpoint(
            &settings.endpoint,
            !password.is_empty(),
        )
        .and_then(|_| {
            if self.temporary_connection {
                Ok(())
            } else {
                settings
                    .save_password(&password)
                    .and_then(|_| settings.save())
            }
        });
        if let Err(e) = result {
            self.local_error = e.to_string();
            cx.notify();
            return;
        }
        if self.settings.endpoint != settings.endpoint {
            self.closed_tabs.clear();
        }
        self.settings = settings;
        if unchanged {
            self.local_error.clear();
            cx.notify();
            return;
        }
        self.open_tabs = self.settings.host().open_tabs;
        self.state.active_agent.clear();
        self.composer
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.close_surface(window, cx);
        self.allow_collaboration = false;
        if let Ok(base) = share_base_for(&self.settings) {
            self.share_base
                .update(cx, |s, cx| s.set_value(base, window, cx));
        }
        self.connection_generation += 1;
        self.observer = None;
        self.worker = None;
        self.pending_send = None;
        self.optimistic_sends.clear();
        self.queue_ready.clear();
        self.queue_flight = None;
        self.queue_preparing = None;
        self.chat_search = Default::default();
        self.stress = false;
        self.state = Snapshot::default();
        self.local_error.clear();
        self.responding.clear();
        self.connected_password = Some(password.clone());
        let worker = paseo_native_client::start(
            self.runtime.handle(),
            ConnectionConfig {
                endpoint: self.settings.endpoint.clone(),
                client_id: self.settings.client_id.clone(),
                password,
                active_agent: self.settings.host().active_agent,
                open_tabs: self.settings.host().open_tabs,
                cache_dir: if self.temporary_connection {
                    None
                } else {
                    Settings::timeline_cache_dir().ok()
                },
            },
        );
        let mut updates = worker.updates.clone();
        let generation = self.connection_generation;
        self.observer = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                if updates.changed().await.is_err() {
                    let _ = this.update_in(cx, |this, window, cx| {
                        if generation == this.connection_generation {
                            let mut state = this.state.clone();
                            state.connected = false;
                            state.ready = false;
                            state.busy = false;
                            state.share_busy = false;
                            state.view_loading = false;
                            state.providers_loading = false;
                            state.status = "连接已停止，请检查错误后重新连接。".into();
                            if state.error.is_empty() {
                                state.error = "连接任务已结束，请重新连接。".into();
                            }
                            this.receive(state, window, cx);
                        }
                    });
                    break;
                }
                let state = updates.borrow_and_update().clone();
                if this
                    .update_in(cx, |this, window, cx| {
                        if generation == this.connection_generation {
                            this.receive(state, window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        self.worker = Some(worker);
        cx.notify();
    }
    fn apply_optimistic_sends(&mut self, state: &mut Snapshot) {
        if self.optimistic_sends.is_empty() {
            return;
        }
        let active_agent = state.active_agent.clone();
        // Drop optimistic messages once the daemon returns the canonical entry.
        self.optimistic_sends.retain(|pending| {
            if pending.agent_id != active_agent {
                return true;
            }
            !state.timeline.entries.iter().any(|entry| {
                text(&entry.item, "clientMessageId") == pending.id
                    || text(&entry.item, "messageId") == pending.id
            })
        });
        let to_append: Vec<Arc<paseo_native_protocol::TimelineEntry>> = self
            .optimistic_sends
            .iter()
            .filter(|pending| pending.agent_id == active_agent)
            .map(|pending| pending.entry.clone())
            .collect();
        if !to_append.is_empty() {
            let timeline = Arc::make_mut(&mut state.timeline);
            timeline.entries.extend(to_append);
            timeline.revision = timeline.revision.wrapping_add(1);
        }
    }
    fn rollback_optimistic_send(
        &mut self,
        failed_id: &str,
        error: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pos) = self
            .optimistic_sends
            .iter()
            .position(|pending| pending.id == failed_id)
        else {
            return;
        };
        let pending = self.optimistic_sends.remove(pos);
        let key = draft_key(&self.settings.endpoint, &pending.agent_id);
        let sent_key = format!("sent:{}", draft_key(&self.settings.endpoint, &pending.id));
        if !self.images.contains_key(&key)
            && let Some(imgs) = self.images.remove(&sent_key)
        {
            self.images.insert(key.clone(), imgs);
            self.persist_images();
        }
        if !self.attachments.contains_key(&key)
            && let Some(atts) = self.attachments.remove(&sent_key)
        {
            self.attachments.insert(key.clone(), atts);
            self.persist_attachments();
        }
        if !pending.pasted_texts.is_empty() && !self.pasted_texts.contains_key(&key) {
            self.pasted_texts.insert(key.clone(), pending.pasted_texts);
        }
        if self.state.active_agent == pending.agent_id && self.composer.read(cx).value().is_empty()
        {
            self.composer
                .update(cx, |s, cx| s.set_value(pending.raw_body, window, cx));
        } else if !self.drafts.contains_key(&key) && !pending.raw_body.is_empty() {
            self.drafts.insert(key, pending.raw_body);
        }
        self.local_error = error;
    }
    fn receive(&mut self, mut state: Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((failed_id, error)) = state.failed_send.clone()
            && self.state.failed_send.as_ref().map(|(id, _)| id.as_str())
                != Some(failed_id.as_str())
        {
            self.rollback_optimistic_send(&failed_id, error, window, cx);
        }
        self.apply_optimistic_sends(&mut state);
        self.receive_sidebar_actions(&state, window, cx);
        self.track_queue_updates(&state);
        if self.adding_project
            && !state.busy
            && (!state.connected
                || !state.error.is_empty()
                || state.added_project != self.state.added_project)
        {
            self.adding_project = false;
            if state.error.is_empty()
                && let Some(id) = &state.added_project
            {
                self.projects_open.insert(id.clone());
                self.close_surface(window, cx);
                self.notice = "项目已添加，点击项目右侧 + 开始任务。".into();
            }
        }
        let editor_was_draft = self.active_fork_draft.is_some();
        let timing_changed = self.state.timeline.revision != state.timeline.revision
            || transcript::is_active(&self.state) != transcript::is_active(&state);
        let submitted = state
            .submitted_draft
            .as_ref()
            .filter(|id| self.draft_submitting.as_ref() == Some(*id))
            .cloned();
        if let Some(id) = submitted {
            if let Some(d) = self.fork_drafts.iter().find(|d| d.id == id) {
                let key = draft_key(&self.settings.endpoint, &id);
                let message = d.message_id.clone();
                self.sent_images(&key, &message);
                self.sent_attachments(&key, &message);
                self.pasted_texts.remove(&key);
            }
            self.fork_drafts.retain(|d| d.id != id);
            if self.active_fork_draft.as_ref() == Some(&id) {
                self.active_fork_draft = None;
                self.draft_restore_pending = true;
            }
            self.draft_submitting = None;
            self.persist_fork_drafts();
        } else if self.draft_submitting.is_some()
            && (!state.connected || (!state.busy && !state.error.is_empty()))
        {
            if let Some(id) = self
                .draft_submitting
                .as_ref()
                .filter(|id| state.rejected_draft.as_ref() == Some(*id))
            {
                if let Some(d) = self.fork_drafts.iter_mut().find(|d| &d.id == id) {
                    d.creation_key = uuid::Uuid::new_v4().to_string();
                    d.message_id = uuid::Uuid::new_v4().to_string();
                }
                self.persist_fork_drafts();
            }
            self.draft_submitting = None;
        }
        let keep_draft = self.active_draft().is_some();
        let switched = self.state.active_agent != state.active_agent;
        let replaced = !switched
            && !self.state.timeline.epoch.is_empty()
            && (self.state.timeline.epoch != state.timeline.epoch
                || self.state.timeline.reset_count != state.timeline.reset_count);
        let became_ready = !self.state.ready && state.ready;
        if self.creating && switched && !state.active_agent.is_empty() {
            self.creating = false;
            self.close_surface(window, cx);
        } else if self.creating && (!state.connected || (!state.busy && !state.error.is_empty())) {
            self.creating = false;
        }
        let mut restored_from_cache = false;
        if switched && !keep_draft {
            self.close_surface(window, cx);
            self.allow_collaboration = false;
            self.outline_hovered = None;
            self.outline_scroll = ScrollHandle::default();
            self.commands_requested = None;
            self.files_requested = None;
            self.completion_dismissed = None;
            self.auto_older_key = None;
            self.recall_index = None;
            self.recall_draft.clear();
            self.chat_search = Default::default();
            if !editor_was_draft && !self.draft_restore_pending {
                self.stash_draft(cx);
            }
            self.remember_history_view();
            let draft = self
                .drafts
                .get(&draft_key(&self.settings.endpoint, &state.active_agent))
                .cloned()
                .unwrap_or_default();
            self.composer
                .update(cx, |s, cx| s.set_value(draft, window, cx));
            restored_from_cache = self.restore_history_view(&state, cx);
        } else if replaced {
            self.outline_hovered = None;
            self.auto_older_key = None;
            self.chat_search = Default::default();
            self.reset_history_view(&state, cx);
        } else if !switched && self.state.timeline.revision != state.timeline.revision {
            history_view::sync_list_entries(
                &self.list,
                &self.state.timeline.entries,
                &state.timeline.entries,
            );
        }
        if let Some((id, agent, body)) = &self.pending_send {
            if state.sent_message.as_deref() == Some(id) {
                if state.active_agent == *agent && self.composer.read(cx).value().as_ref() == body {
                    self.composer
                        .update(cx, |s, cx| s.set_value("", window, cx));
                }
                let image_key = draft_key(&self.settings.endpoint, agent);
                let sent_id = id.clone();
                self.sent_images(&image_key, &sent_id);
                self.sent_attachments(&image_key, &sent_id);
                self.pasted_texts.remove(&image_key);
                self.drafts.remove(&image_key);
                self.pending_send = None;
            } else if !state.connected || (!state.busy && !state.error.is_empty()) {
                self.pending_send = None;
            }
        }
        let workspace_changed = !Arc::ptr_eq(&self.state.workspaces, &state.workspaces);
        let agents_changed = !Arc::ptr_eq(&self.state.agents, &state.agents);
        let providers_changed = !Arc::ptr_eq(&self.state.providers, &state.providers);
        let permissions_changed = self.state.permissions != state.permissions;
        let config_changed = {
            let old = self
                .state
                .agents
                .iter()
                .find(|a| text(a, "id") == state.active_agent);
            let new = state
                .agents
                .iter()
                .find(|a| text(a, "id") == state.active_agent);
            [
                "provider",
                "model",
                "currentModeId",
                "thinkingOptionId",
                "title",
                "availableModes",
                "controls",
                "options",
            ]
            .iter()
            .any(|key| old.map(|a| &a[*key]) != new.map(|a| &a[*key]))
        };
        if !state.connected || (state.error != self.state.error && !state.error.is_empty()) {
            self.responding.clear();
        }
        if self.pending_stop.as_ref().is_some_and(|(id, revision)| {
            !state.connected || (state.stop_completed > *revision && state.stop_agent == *id)
        }) {
            self.pending_stop = None;
        }
        if let Some(share) = &state.share
            && self.state.share.as_ref().map(|s| &s.url) != Some(&share.url)
        {
            self.share_link
                .update(cx, |s, cx| s.set_value(share.url.clone(), window, cx));
            cx.write_to_clipboard(ClipboardItem::new_string(share.url.clone()));
        }
        if let Some((file_name, attachment)) = &state.uploaded_file
            && self.state.uploaded_file.as_ref().map(|(_, prev)| &prev.id) != Some(&attachment.id)
        {
            self.receive_uploaded_file(file_name, attachment.clone(), cx);
        }
        let prepared = state
            .prepared_fork
            .as_ref()
            .filter(|f| {
                self.pending_fork
                    .as_ref()
                    .is_some_and(|p| p.request_id == f.request_id)
            })
            .cloned();
        let preparation_error = state
            .failed_fork
            .as_ref()
            .filter(|(id, _)| {
                self.pending_fork
                    .as_ref()
                    .is_some_and(|p| &p.request_id == id)
            })
            .map(|(_, error)| error.clone())
            .or_else(|| {
                (self.pending_fork.is_some() && !state.connected).then(|| state.error.clone())
            });
        if self.state.attention != state.attention
            && let Some(attention) = state.attention.as_ref()
        {
            self.handle_attention_notification(attention);
        }
        if switched {
            self.staged_provider_switch = None;
            self.provider_controls_requested = None;
        }
        self.state = state;
        self.finish_queue_preparation(cx);
        self.send_next_queued(cx);
        if let Some(staged) = &self.staged_provider_switch {
            let current_agent = self.current_agent();
            let provider = text(&current_agent, "provider");
            if provider == staged.provider {
                self.staged_provider_switch = None;
                self.provider_controls_requested = None;
            }
        }
        let active_now = transcript::is_active(&self.state);
        let entries_len = self.state.timeline.entries.len();
        // Compaction transitions must update immediately, even when the timing
        // footer derivation below is throttled during a streaming response.
        let mut compaction_changed = false;
        if switched || replaced || timing_changed {
            let rows = compaction::derive(&self.state.timeline.entries);
            compaction_changed = rows != self.compactions;
            if compaction_changed && (!switched || restored_from_cache) && !replaced {
                self.list.remeasure_items(0..entries_len);
            }
            self.compactions = rows;
        }
        let structural_change = switched
            || replaced
            || compaction_changed
            || entries_len != self.last_derived_len
            || active_now != self.last_derived_active;
        let should_derive = structural_change
            || (timing_changed
                && self
                    .last_derived_at
                    .is_none_or(|at| at.elapsed() >= std::time::Duration::from_millis(250)));
        if should_derive {
            let mut folds = chat_preferences::fold_for_display(
                &self.state.timeline.entries,
                active_now,
                &self.expanded_turns,
                self.settings.chat.display,
            );
            folds.hidden.extend(&self.compactions.hidden);
            if (!switched || restored_from_cache)
                && !replaced
                && folds.hidden != self.folded_turns.hidden
            {
                // Remeasure in place instead of splicing 0..len, which GPUI resets
                // to item_ix = 0 whenever the scroll anchor is inside the range.
                self.list.remeasure_items(0..entries_len);
            }
            self.folded_turns = folds;
        }
        self.outline_tick(window, cx);
        if self.draft_restore_pending && self.active_fork_draft.is_none() {
            self.restore_conversation_editor(window, cx);
        }
        if let Some(prepared) = prepared {
            self.finish_fork_preparation(prepared, window, cx);
        } else if let Some(error) = preparation_error {
            self.pending_fork = None;
            self.fork_menu = None;
            self.local_error = error;
        }
        if should_derive {
            self.reply_timings = transcript::derive(&self.state.timeline.entries, active_now);
            self.last_derived_at = Some(std::time::Instant::now());
            self.last_derived_len = entries_len;
            self.last_derived_active = active_now;
        }
        let mut tab_preferences_changed = false;
        if self.state.ready {
            let previous_tabs_len = self.open_tabs.len();
            self.open_tabs
                .retain(|id| self.state.agents.iter().any(|a| text(a, "id") == id));
            let mut tabs_changed = self.open_tabs.len() != previous_tabs_len;
            if !self.state.active_agent.is_empty()
                && !self.open_tabs.contains(&self.state.active_agent)
                && !self
                    .settings
                    .host()
                    .dismissed_tabs
                    .contains(&self.state.active_agent)
            {
                self.open_tabs.push(self.state.active_agent.clone());
                tabs_changed = true;
            }
            if tabs_changed {
                self.sync_open_tabs();
            }
            tab_preferences_changed = tabs_changed;
            if switched || became_ready || agents_changed {
                tab_preferences_changed |= self.reconcile_workspace_tab_order();
            }
        }
        if (switched || became_ready) && !self.state.active_agent.is_empty() {
            let agent = self
                .state
                .agents
                .iter()
                .find(|a| text(a, "id") == self.state.active_agent);
            if let Some(workspace) = agent.and_then(|a| {
                self.state
                    .workspaces
                    .iter()
                    .find(|w| w["id"] == a["workspaceId"])
            }) {
                self.projects_open
                    .insert(text(workspace, "projectId").to_string());
            } else {
                self.projects_open.insert("unassigned".into());
            }
        }
        if switched {
            let dismissed = self
                .settings
                .host()
                .dismissed_tabs
                .contains(&self.state.active_agent);
            self.settings.host_mut().active_agent = if dismissed {
                String::new()
            } else {
                self.state.active_agent.clone()
            };
            let agent = self.current_agent();
            if !dismissed && let Some(workspace) = agent["workspaceId"].as_str() {
                self.settings
                    .host_mut()
                    .workspace_agents
                    .insert(workspace.into(), self.state.active_agent.clone());
            }
            self.settings.host_mut().open_tabs = self.open_tabs.clone();
            self.save_settings_async();
        } else if tab_preferences_changed {
            self.settings.host_mut().open_tabs = self.open_tabs.clone();
            self.save_settings_async();
        }
        if switched || config_changed {
            self.update_current_controls(window, cx);
        }
        self.ensure_provider_controls(cx);
        if workspace_changed {
            let items = self
                .state
                .workspaces
                .iter()
                .map(|w| Choice::plain(workspace_label(w)))
                .collect::<Vec<_>>();
            self.workspace.update(cx, |s, cx| {
                s.set_items(SearchableVec::new(items.clone()), window, cx)
            });
            self.new_workspace.update(cx, |s, cx| {
                s.set_items(SearchableVec::new(items), window, cx)
            });
        }
        if providers_changed {
            let providers = self
                .state
                .providers
                .iter()
                .filter(|p| p["enabled"] != false)
                .map(|p| Choice::from(p, "provider"))
                .collect::<Vec<_>>();
            let first = providers.iter().position(|p| !p.unavailable);
            self.provider.update(cx, |s, cx| {
                s.set_items(SearchableVec::new(providers), window, cx);
                if s.selected_value().is_none() {
                    s.set_selected_index(first.map(IndexPath::new), window, cx);
                }
            });
            self.update_models(window, cx);
            self.update_current_controls(window, cx);
        }
        self.advance_chat_search(cx);
        if permissions_changed || switched {
            self.rebuild_questions(window, cx);
        }
        if self.active_dialog.is_some() {
            window.refresh();
        }
        cx.notify();
    }
    fn update_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let provider = chosen(&self.provider, cx);
        let p = self
            .state
            .providers
            .iter()
            .find(|p| text(p, "provider") == provider);
        let models = p
            .and_then(|p| p["models"].as_array())
            .map(|m| {
                m.iter()
                    .filter(|m| m["isSelectable"] != false)
                    .map(|m| Choice::from(m, "id"))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let modes = p
            .and_then(|p| p["modes"].as_array())
            .map(|m| m.iter().map(|m| Choice::from(m, "id")).collect::<Vec<_>>())
            .unwrap_or_default();
        self.model.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(models), window, cx)
        });
        self.mode.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(modes), window, cx)
        });
        self.update_thinking(false, window, cx);
    }
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send_with_behavior(self.settings.chat.send_behavior, window, cx);
    }
    fn send_with_behavior(
        &mut self,
        mut behavior: paseo_native_client::controller::SendBehavior,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.active_draft().is_some() {
            self.submit_fork_draft(window, cx);
            return true;
        }
        let running = self.active_draft().is_none()
            && (matches!(
                text(&self.current_agent(), "status"),
                "running" | "initializing"
            ) || !self.state.permissions.is_empty());
        if running
            && self.staged_provider_switch.is_none()
            && behavior == paseo_native_client::controller::SendBehavior::Queue
            && self.state.can_queue
            && self.pending_send.is_none()
            && !self.images_busy()
            && self.uploads_pending.is_empty()
        {
            // Match the web client: a queued send stays in a local queue shown
            // above the composer instead of disappearing into the daemon.
            self.queue_current_input(window, cx);
            return true;
        }
        if !self.state.permissions.is_empty()
            && behavior == paseo_native_client::controller::SendBehavior::Queue
        {
            behavior = paseo_native_client::controller::SendBehavior::Interrupt;
        }
        let raw_body = self.composer.read(cx).value().to_string();
        let pasted = self.current_pasted_texts();
        let body = composer_assist::combine_with_pasted_texts(&raw_body, &pasted);
        let attachments = self.current_attachments();
        let images = self.current_images();
        if !self.state.ready
            || self.state.busy
            || self.state.active_agent.is_empty()
            || (body.trim().is_empty() && images.is_empty() && attachments.is_empty())
            || self.images_busy()
            || !self.uploads_pending.is_empty()
            || self.pending_send.is_some()
        {
            return false;
        }
        if self
            .state
            .agents
            .iter()
            .any(|a| text(a, "id") == self.state.active_agent && a["archivedAt"].is_string())
        {
            self.local_error = "请先取消归档后再发送消息。".into();
            cx.notify();
            return false;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let agent_id = self.state.active_agent.clone();
        self.record_sent_history(&raw_body);
        if self.stress {
            let mut state = self.state.clone();
            let timeline = Arc::make_mut(&mut state.timeline);
            let seq = timeline.entries.last().map(|e| e.seq_end + 1).unwrap_or(1);
            timeline
                .entries
                .push(Arc::new(paseo_native_protocol::TimelineEntry {
                    item: json!({"type":"user_message","messageId":id,"text":body}),
                    seq_start: seq,
                    seq_end: seq,
                    timestamp: String::new(),
                    turn_id: Some(format!("preview-{seq}")),
                }));
            timeline.revision += 1;
            state.sent_message = Some(id);
            self.composer
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.receive(state, window, cx);
            self.follow_latest();
            return true;
        }
        let command = if let Some(staged) = self.staged_provider_switch.clone() {
            let provider_options =
                (!staged.options.is_empty()).then_some(Value::Object(staged.options));
            Command::ProviderSwitch {
                agent_id: agent_id.clone(),
                provider: staged.provider,
                model: (!staged.model.is_empty()).then_some(staged.model),
                mode: (!staged.mode.is_empty()).then_some(staged.mode),
                thinking: (!staged.thinking.is_empty()).then_some(staged.thinking),
                provider_options,
                images: images.clone(),
                attachments: attachments.clone(),
                text: body.clone(),
                message_id: id.clone(),
            }
        } else {
            Command::Send {
                target: None,
                prepared_images: Vec::new(),
                images: images.clone(),
                attachments: attachments.clone(),
                text: body.clone(),
                message_id: id.clone(),
                behavior,
            }
        };
        let Some(worker) = &self.worker else {
            self.local_error = "连接未就绪，请稍后再试".into();
            cx.notify();
            return false;
        };
        if let Err(e) = worker.commands.try_send(command) {
            self.local_error = format!("操作未发送：{e}");
            cx.notify();
            return false;
        }
        // Optimistic UI: clear composer immediately and append the user message
        // before the upload/RPC completes, matching the original app.
        let image_key = draft_key(&self.settings.endpoint, &agent_id);
        self.sent_images(&image_key, &id);
        self.sent_attachments(&image_key, &id);
        self.pasted_texts.remove(&image_key);
        self.drafts.remove(&image_key);
        self.composer
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.local_error.clear();
        let seq = self
            .state
            .timeline
            .entries
            .last()
            .map(|e| e.seq_end + 1)
            .unwrap_or(1);
        let mut item = json!({
            "type": "user_message",
            "clientMessageId": id,
            "messageId": id,
            "text": body,
        });
        if !images.is_empty() {
            item["images"] = json!(images.iter().map(|_| json!({})).collect::<Vec<_>>());
        }
        let entry = Arc::new(paseo_native_protocol::TimelineEntry {
            item,
            seq_start: seq,
            seq_end: seq,
            timestamp: chrono::Utc::now().to_rfc3339(),
            turn_id: None,
        });
        self.optimistic_sends.push(OptimisticSend {
            id,
            agent_id,
            raw_body,
            pasted_texts: pasted,
            entry: entry.clone(),
        });
        let old_len = self.state.timeline.entries.len();
        let timeline = Arc::make_mut(&mut self.state.timeline);
        timeline.entries.push(entry);
        timeline.revision = timeline.revision.wrapping_add(1);
        self.list.splice(old_len..old_len, 1);
        self.follow_latest();
        cx.notify();
        true
    }
    fn respond(&mut self, request: &Value, action: Value, cx: &mut Context<Self>) {
        let id = text(request, "id").to_string();
        if self.responding.contains(&id) {
            return;
        }
        self.responding.insert(id.clone());
        self.dispatch(
            Command::Permission {
                agent_id: self.state.active_agent.clone(),
                request_id: id.clone(),
                response: action,
            },
            cx,
        );
        if !self.state.ready || !self.local_error.is_empty() {
            self.responding.remove(&id);
        }
    }
    fn row(&mut self, index: usize, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        if self.folded_turns.hidden.contains(&index) {
            return div().h_0().into_any_element();
        }
        let Some(entry) = self.state.timeline.entries.get(index).cloned() else {
            return div().into_any_element();
        };
        let key = entry.key();
        let kind = text(&entry.item, "type");
        if let Some(marker) = self.provider_switch_marker(index, key.clone(), &entry.item, cx) {
            return marker;
        }
        if kind == "compaction"
            && let Some(marker) = self.compactions.render(
                index,
                key.clone(),
                self.settings.appearance.content_width,
                self.chat_gutter(),
                colors,
            )
        {
            return marker;
        }
        let tool_group_anchor =
            matches!(kind, "tool_call" | "reasoning") && self.folded_turns.summaries.contains_key(&index);
        if tool_group_anchor && !self.expanded_turns.contains(&key) {
            return div()
                .id(SharedString::from(key))
                .w_full()
                .px(self.chat_gutter())
                .py(px(1.))
                .flex()
                .justify_center()
                .child(self.content_column().child(self.turn_summary(index, cx)))
                .into_any_element();
        }
        let body = entry.body();
        let user = kind == "user_message";
        let assistant = kind == "assistant_message";
        let todo = kind == "todo";
        let tool = matches!(kind, "tool_call" | "reasoning" | "todo");
        let todo_items = if todo {
            parse_todo_items(&entry.item)
        } else {
            Vec::new()
        };
        let expanded = chat_preferences::details_open(
            kind,
            &self.settings.chat,
            self.detail_overrides.get(&key).copied(),
        );
        let (previous_tool, next_tool) = density::tool_neighbors(
            &self.state.timeline.entries,
            index,
            &self.folded_turns.hidden,
        );
        let mut content = div()
            .when(!user, |content| content.w_full())
            .min_w_0()
            .when(user, |content| content.max_w_full())
            .text_size(px(if tool {
                self.settings.appearance.fonts.code_font_size
            } else {
                self.settings.appearance.fonts.content_font_size
            }))
            .line_height(relative(if tool { 1.25 } else { 1.6 }))
            .when(user, |r| {
                r.px_4()
                    .py(px(10.))
                    .rounded(px(16.))
                    .rounded_tr(px(4.))
                    .border_1()
                    .border_color(rgb(colors.border).alpha(0.55))
                    .bg(self.surface(colors.button_hover, 0.94))
            })
            .when(tool, |r| {
                r.px_1().rounded_md().when(expanded, |r| {
                    r.py(px(4.)).bg(self.surface(colors.surface, 0.65))
                })
            });
        if user {
            content = content.child(self.message_images(&entry.item, cx));
            content = content.child(self.message_attachments(colors, &entry.item, &key));
        }
        if tool_group_anchor {
            content = content.child(self.turn_summary(index, cx));
        }
        if !user && !assistant {
            let todo_diffs = if todo {
                todo_activity_diff(&self.state.timeline.entries, index, &todo_items)
            } else {
                Vec::new()
            };
            if todo && !todo_diffs.is_empty() && !expanded {
                let toggle = key.clone();
                content = content.child(
                    div()
                        .id(("todo-activity", index))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .py(px(2.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.detail_overrides.insert(toggle.clone(), true);
                            this.list.remeasure_items(index..index + 1);
                            cx.notify();
                        }))
                        .children(todo_diffs.into_iter().map(|line| {
                            let (glyph, action, glyph_color) = match line.kind {
                                TodoActivityKind::Added => ("+", "已添加", colors.muted),
                                TodoActivityKind::Completed => ("✓", "已完成", colors.success),
                                TodoActivityKind::Started => ("◉", "已开始", colors.accent),
                            };
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .line_height(rems(18. / 14.))
                                .child(
                                    div()
                                        .w(px(14.))
                                        .flex_shrink_0()
                                        .text_color(rgb(glyph_color))
                                        .child(glyph),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(rgb(colors.muted))
                                        .child(action),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(rgb(colors.text).alpha(0.85))
                                        .child(line.text),
                                )
                        })),
                );
            } else {
                let title = if kind == "reasoning" {
                    "思考过程".into()
                } else if todo {
                    format_todo_title(&todo_items)
                } else if tool {
                    chat_preferences::format_single_tool_title(&entry.item)
                } else {
                    kind.to_string()
                };
                let toggle = key.clone();
                let copy = if todo {
                    format_todo_markdown(&todo_items)
                } else {
                    body.clone()
                };
                content = content.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .line_height(rems(18. / 14.))
                        .when(!tool || expanded, |r| r.mb(px(6.)))
                        .when(tool, |r| {
                            r.child(
                                Button::new(("expand", index))
                                    .icon(if expanded {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .ghost()
                                    .small()
                                    .size(px(20.))
                                    .accessibility_label(if expanded {
                                        "收起详情"
                                    } else {
                                        "展开详情"
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.detail_overrides.insert(toggle.clone(), !expanded);
                                        this.list.remeasure_items(index..index + 1);
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(rems(1.))
                                .text_color(rgb(colors.muted))
                                .child(title),
                        )
                        .when(!tool || expanded, |row| {
                            row.child(
                                Button::new(("copy", index))
                                    .icon(IconName::Copy)
                                    .ghost()
                                    .small()
                                    .size(px(20.))
                                    .accessibility_label("复制消息")
                                    .tooltip("复制消息")
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                                    }),
                            )
                        }),
                );
            }
        }
        if todo && expanded {
            content = content.child(render_todo_list(&todo_items, colors));
        } else if !tool || expanded {
            let font_styles = self.font_styles.clone();
            let text_key = if user || assistant {
                key.clone()
            } else {
                format!("plain:{key}")
            };
            let rendered_text = if user {
                preserve_user_line_breaks(&body)
            } else if assistant {
                body.clone()
            } else {
                fence_plain_text(&body)
            };
            let cached = self.markdown.entry(text_key.clone()).or_insert_with(|| {
                (
                    rendered_text.clone(),
                    cx.new(|cx| TextViewState::markdown(&rendered_text, cx)),
                )
            });
            if cached.0 != rendered_text {
                cached.1.update(cx, |s, cx| s.set_text(&rendered_text, cx));
                cached.0 = rendered_text;
            }
            let block_key = text_key.clone();
            content = content.child(
                TextView::new(&cached.1)
                    .style(font_styles.markdown)
                    .inline_code_style(font_styles.code)
                    .selectable(true)
                    .scrollable(false)
                    .code_block_actions(move |block, _, _| {
                        use std::hash::{Hash, Hasher};
                        let code = block.code().to_string();
                        let mut hasher = std::collections::hash_map::DefaultHasher::new();
                        block_key.hash(&mut hasher);
                        code.hash(&mut hasher);
                        let id = hasher.finish();
                        Button::new(("copy-code-block", id))
                            .icon(IconName::Copy)
                            .ghost()
                            .small()
                            .size(px(24.))
                            .accessibility_label("复制代码")
                            .tooltip("复制代码")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                            })
                            .into_any_element()
                    }),
            );
            // O(1) monotonic LRU stamp instead of scanning a VecDeque on every painted row.
            self.markdown_clock = self.markdown_clock.wrapping_add(1);
            self.markdown_stamps.insert(text_key, self.markdown_clock);
            if self.markdown.len() > 192
                && let Some(evicted) = self
                    .markdown_stamps
                    .iter()
                    .min_by_key(|(_, stamp)| **stamp)
                    .map(|(k, _)| k.clone())
            {
                self.markdown_stamps.remove(&evicted);
                self.markdown.remove(&evicted);
            }
        }
        if let Some(is_current) = self.chat_search_hit(index) {
            content = content
                .rounded_md()
                .border_1()
                .border_color(rgb(if is_current {
                    colors.green
                } else {
                    colors.border
                }));
        }
        let user_group = SharedString::from(format!("user-msg-{index}"));
        let show_reply_footer = assistant
            && transcript::is_final_turn_reply(
                &self.state.timeline.entries,
                index,
                transcript::is_active(&self.state),
            );
        let row_body: AnyElement = if assistant {
            content
                .when(show_reply_footer, |c| {
                    c.child(self.reply_footer(index, &entry, body, cx))
                })
                .into_any_element()
        } else if user {
            div()
                .group(user_group.clone())
                .max_w(relative(0.85))
                .min_w_0()
                .flex()
                .flex_col()
                .items_end()
                .child(content)
                .child(
                    div()
                        .mt(px(2.))
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .justify_end()
                        .opacity(0.)
                        .group_hover(user_group, |s| s.opacity(1.))
                        .child(
                            Button::new(("copy-user", index))
                                .icon(IconName::Copy)
                                .ghost()
                                .small()
                                .size(px(20.))
                                .accessibility_label("复制消息")
                                .tooltip("复制消息")
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(body.clone()))
                                }),
                        ),
                )
                .into_any_element()
        } else {
            content.into_any_element()
        };
        div()
            .id(SharedString::from(key))
            .w_full()
            .px(self.chat_gutter())
            .when(tool, |r| {
                r.pt(px(if previous_tool { 0. } else { 2. }))
                    .pb(px(if next_tool { 0. } else { 4. }))
            })
            .when(!tool, |r| r.pt(px(6.)).pb(px(8.)))
            .flex()
            .flex_col()
            .items_center()
            .child(
                self.content_column()
                    .flex()
                    .when(user, |r| r.justify_end())
                    .child(row_body),
            )
            .child(self.content_column().child(self.turn_summary(index, cx)))
            .into_any_element()
    }
    fn permission_card(&mut self, request: Value, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        if text(&request, "kind") == "question" {
            return self.question_card(request, cx);
        }
        let id = text(&request, "id").to_string();
        let disabled = self.responding.contains(&id) || !self.state.ready;
        let command = text(&request["input"], "command");
        let title = if !text(&request, "title").is_empty() {
            text(&request, "title").to_string()
        } else if !command.is_empty() {
            format!("Run command: {command}")
        } else if !text(&request, "name").is_empty() {
            text(&request, "name").to_string()
        } else {
            "Permission required".to_string()
        };
        let mut card = div()
            .p_3()
            .border_1()
            .border_color(rgb(colors.border))
            .rounded_md()
            .bg(self.surface(colors.surface, 0.72))
            .mb_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(rems(16. / 14.))
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(colors.muted))
                    .child(text(&request, "description").to_string()),
            );
        {
            if !command.is_empty() {
                card = card.child(
                    div()
                        .rounded_md()
                        .bg(self.surface(colors.page, 0.72))
                        .p_3()
                        .text_sm()
                        .child(format!("$ {command}")),
                );
            } else if !request["input"].is_null() {
                card = card.child(
                    div()
                        .rounded_md()
                        .bg(self.surface(colors.page, 0.72))
                        .p_3()
                        .text_sm()
                        .child(serde_json::to_string_pretty(&request["input"]).unwrap_or_default()),
                );
            }
            card = card.child(
                div()
                    .mt_1()
                    .text_sm()
                    .text_color(rgb(colors.muted))
                    .child("你想如何继续？（Alt+Y 允许 · Alt+N 拒绝）"),
            );
            let mut actions = div().flex().items_center().flex_wrap().gap_2().mt_1();
            if let Some(items) = request["actions"].as_array().filter(|a| !a.is_empty()) {
                let has_deny = items
                    .iter()
                    .any(|action| text(action, "behavior") == "deny");
                if !has_deny {
                    let r = request.clone();
                    actions = actions.child(
                        Button::new(SharedString::from(format!("deny-{id}")))
                            .icon(IconName::Close)
                            .label("拒绝")
                            .secondary()
                            .small()
                            .disabled(disabled)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.respond(
                                    &r,
                                    json!({"behavior":"deny","message":"User declined"}),
                                    cx,
                                )
                            })),
                    );
                }
                for action in items {
                    let r = request.clone();
                    let action = action.clone();
                    let allow = text(&action, "behavior") == "allow";
                    actions = actions.child(
                        Button::new(SharedString::from(format!(
                            "{id}-{}",
                            text(&action, "id")
                        )))
                        .icon(if allow {
                            IconName::Check
                        } else {
                            IconName::Close
                        })
                        .label(text(&action, "label").to_string())
                        .when(allow, |button| button.primary())
                        .when(!allow, |button| button.secondary())
                        .small()
                        .disabled(disabled)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.respond(
                                &r,
                                json!({"behavior":action["behavior"],"selectedActionId":action["id"]}),
                                cx,
                            )
                        })),
                    );
                }
            } else {
                let r = request.clone();
                actions = actions.child(
                    Button::new(SharedString::from(format!("allow-{id}")))
                        .icon(IconName::Close)
                        .label("拒绝")
                        .secondary()
                        .small()
                        .disabled(disabled)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.respond(
                                &r,
                                json!({"behavior":"deny","message":"User declined"}),
                                cx,
                            )
                        })),
                );
                let r = request.clone();
                actions = actions.child(
                    Button::new(SharedString::from(format!("accept-{id}")))
                        .icon(IconName::Check)
                        .label("接受")
                        .primary()
                        .small()
                        .disabled(disabled)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.respond(&r, json!({"behavior":"allow"}), cx)
                        })),
                );
            }
            card = card.child(actions);
        }
        if self.responding.contains(&id) {
            card = card.child("已发送，等待 daemon 确认；可刷新核对。");
        }
        card.into_any_element()
    }
    /// The daemon emits one attention event per task. Its `shouldNotify`
    /// decision already accounts for the focused agent and app visibility, so
    /// the native client only needs stable event deduplication here.
    fn handle_attention_notification(&mut self, attention: &AttentionNotification) {
        let event_key = format!(
            "{}:{}:{}",
            attention.agent_id, attention.reason, attention.timestamp
        );
        if self.attention_notified.contains_key(&event_key) {
            return;
        }
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        self.attention_notified.insert(event_key, now_ms);
        if let Err(error) =
            crate::notify::send_toast(&attention.title, &attention.body, &attention.agent_id)
        {
            tracing::warn!(%error, agent_id = %attention.agent_id, "无法显示会话通知");
        }
    }
    fn load_stress(&mut self, cx: &mut Context<Self>) {
        let mut timeline = paseo_native_protocol::Timeline::default();
        for i in 0..10000 {
            timeline.entries.push(Arc::new(paseo_native_protocol::TimelineEntry{seq_start:i+1,seq_end:i+1,timestamp:String::new(),turn_id:None,
            item:json!({"type":if i%2==0{"user_message"}else{"assistant_message"},"messageId":format!("stress-{i}"),
                "text":format!("## 消息 {i}\n\n中文、emoji 🦀 和 **Markdown**。\n\n```rust\nfn main() {{ println!(\"Paseo Native\"); }}\n```\n\n- 长会话滚动验证\n- 输入法与复制验证")})}));
        }
        timeline.revision = 1;
        self.state.timeline = Arc::new(timeline);
        self.compactions = Default::default();
        self.todo_panel_open = false;
        self.state.active_agent = "offline-stress".into();
        self.list.reset(10000);
        self.follow_latest();
        self.settings_page = false;
        self.stress = true;
        cx.notify();
    }
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = *palette(cx);
        let page = if self.settings_page {
            self.settings_view(window, cx)
        } else {
            self.chat_view(window, cx)
        };
        let mut root = div()
            .id("desktop-root")
            .relative()
            .size_full()
            .text_size(rems(1.))
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if this.sidebar_resizing {
                    this.settings.sidebar_width = event.position.x.as_f32().clamp(
                        crate::config::MIN_SIDEBAR_WIDTH,
                        crate::config::MAX_SIDEBAR_WIDTH,
                    );
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.sidebar_resizing {
                        this.sidebar_resizing = false;
                        if !this.temporary_connection {
                            let _ = this.settings.save();
                        }
                        cx.notify();
                    }
                }),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                let ctrl = event.keystroke.modifiers.control;
                let shift = event.keystroke.modifiers.shift;
                let alt = event.keystroke.modifiers.alt;
                if alt
                    && !ctrl
                    && !shift
                    && this.active_dialog.is_none()
                    && !this.settings_page
                    && this.state.ready
                    && let Some(req) = this
                        .state
                        .permissions
                        .iter()
                        .find(|p| text(p, "kind") != "question")
                        .cloned()
                {
                    let req_id = text(&req, "id");
                    if !this.responding.contains(req_id) {
                        if key == "y" {
                            let behavior = req["actions"]
                                .as_array()
                                .and_then(|a| a.iter().find(|x| text(x, "behavior") == "allow"))
                                .map(|x| json!({"behavior":"allow","selectedActionId":x["id"]}))
                                .unwrap_or_else(|| json!({"behavior":"allow"}));
                            this.respond(&req, behavior, cx);
                            cx.stop_propagation();
                            return;
                        } else if key == "n" {
                            this.respond(
                                &req,
                                json!({"behavior":"deny","message":"User declined"}),
                                cx,
                            );
                            cx.stop_propagation();
                            return;
                        }
                    }
                }
                if ctrl && !alt {
                    match (key, shift) {
                        ("b", false) => {
                            this.sidebar_visible = !this.sidebar_visible;
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                        ("f", false) if this.active_dialog.is_none() && !this.settings_page => {
                            this.open_chat_search(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        ("k", false) if this.active_dialog.is_none() && !this.settings_page => {
                            this.sidebar_visible = true;
                            this.search_visible = true;
                            this.search.update(cx, |s, cx| s.focus(window, cx));
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                        ("n", false) | ("t", false)
                            if this.active_dialog.is_none() && !this.settings_page =>
                        {
                            this.new_workspace_hint = this.current_agent()["workspaceId"]
                                .as_str()
                                .map(str::to_string);
                            this.open_surface(DialogKind::New, window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        ("w", false)
                            if this.active_dialog.is_none()
                                && !this.settings_page
                                && this.active_fork_draft.is_none() =>
                        {
                            let id = this.state.active_agent.clone();
                            this.close_tab(&id, cx);
                            cx.stop_propagation();
                            return;
                        }
                        ("t", true) if this.active_dialog.is_none() && !this.settings_page => {
                            this.reopen_closed_tab(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        _ => {}
                    }
                }
                if !ctrl && !alt {
                    let composer_focused =
                        this.composer.read(cx).focus_handle(cx).is_focused(window);
                    if composer_focused {
                        if let Some((trigger, items)) = this.active_completions(cx) {
                            match key {
                                "up" => {
                                    this.completion_index = if this.completion_index == 0 {
                                        items.len().saturating_sub(1)
                                    } else {
                                        this.completion_index - 1
                                    };
                                    cx.notify();
                                    cx.stop_propagation();
                                    return;
                                }
                                "down" => {
                                    this.completion_index =
                                        (this.completion_index + 1) % items.len();
                                    cx.notify();
                                    cx.stop_propagation();
                                    return;
                                }
                                "tab" => {
                                    let idx =
                                        this.completion_index.min(items.len().saturating_sub(1));
                                    if let Some(item) = items.get(idx) {
                                        this.accept_completion(&trigger, item, window, cx);
                                        cx.stop_propagation();
                                        return;
                                    }
                                }
                                "escape" => {
                                    this.completion_dismissed = Some(trigger);
                                    cx.notify();
                                    cx.stop_propagation();
                                    return;
                                }
                                _ => {}
                            }
                        } else if matches!(key, "up" | "down")
                            && this.handle_composer_recall(key == "up", window, cx)
                        {
                            cx.stop_propagation();
                            return;
                        }
                    }
                    if key == "escape" {
                        if this.pasted_preview.is_some() {
                            this.pasted_preview = None;
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                        if this.chat_search.open {
                            this.close_chat_search(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                    }
                }
            }))
            .child(page);
        if let Some(pasted) = self.pasted_preview.clone() {
            root = root.child(
                div()
                    .id("pasted-preview-overlay")
                    .absolute()
                    .inset_0()
                    .bg(rgb(0x000000).alpha(0.72))
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_8()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pasted_preview = None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .id("pasted-preview-dialog")
                            .w(px(760.))
                            .max_w_full()
                            .max_h_full()
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(colors.border))
                            .bg(rgb(colors.surface))
                            .flex()
                            .flex_col()
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .px_4()
                                    .py_3()
                                    .border_b_1()
                                    .border_color(rgb(colors.border))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(
                                        format!(
                                            "粘贴文本 · {} 行 · {} 字符",
                                            pasted.lines, pasted.chars
                                        ),
                                    ))
                                    .child(
                                        Button::new("close-pasted-preview")
                                            .icon(IconName::Close)
                                            .ghost()
                                            .small()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.pasted_preview = None;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .p_4()
                                    .overflow_y_scrollbar()
                                    .text_sm()
                                    .text_color(rgb(colors.text))
                                    .child(gpui_kit::component::label::Label::new(pasted.content)),
                            ),
                    ),
            );
        }
        if let Some(path) = self.image_preview.clone() {
            // Full-screen image preview, matching the original client: click
            // anywhere or press Escape to close.
            root = root.child(
                div()
                    .id("image-preview-overlay")
                    .absolute()
                    .inset_0()
                    .bg(rgb(0x000000).alpha(0.88))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.image_preview = None;
                        cx.notify();
                    }))
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                        if event.keystroke.key == "escape" {
                            this.image_preview = None;
                            cx.notify();
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        img(path)
                            .max_w_full()
                            .max_h_full()
                            .object_fit(ObjectFit::Contain),
                    ),
            );
        }
        if !self.settings_page
            && let Some(card) = self.hover_card.clone()
        {
            let status_color = match card.status.as_str() {
                "running" => colors.green,
                "needs_input" => colors.warning,
                "failed" => colors.error,
                "attention" => colors.warning,
                _ => colors.subtle,
            };
            let status_label = match card.status.as_str() {
                "running" => "运行中",
                "needs_input" => "等待输入",
                "failed" => "出错",
                "attention" => "需要关注",
                _ => "空闲",
            };
            let sidebar_edge = if self.sidebar_visible { 331.0 } else { 10.0 };
            let card_top = px(card
                .y
                .max(48.0)
                .min(window.viewport_size().height.as_f32() - 150.0));
            root = root.child(
                div().absolute().left(px(sidebar_edge)).top(card_top).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .px_3()
                        .py(px(10.))
                        .min_w(px(220.))
                        .max_w(px(320.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(colors.border))
                        .bg(rgb(colors.surface).alpha(0.985))
                        .shadow_md()
                        .text_sm()
                        .text_color(rgb(colors.text))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().size(px(8.)).rounded_full().bg(rgb(status_color)))
                                .child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .child(card.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .flex_none()
                                        .text_color(rgb(colors.muted))
                                        .child(status_label),
                                ),
                        )
                        .when(!card.branch.is_empty(), |c| {
                            c.child(
                                div()
                                    .text_color(rgb(colors.muted))
                                    .truncate()
                                    .child(format!("分支 · {}", card.branch)),
                            )
                        })
                        .when(!card.detail.is_empty(), |c| {
                            c.child(
                                div()
                                    .text_color(rgb(colors.muted))
                                    .line_height(relative(1.4))
                                    .child(card.detail.clone()),
                            )
                        }),
                ),
            );
        }
        root.into_any_element()
    }
}

fn fence_plain_text(body: &str) -> String {
    let mut max_run = 0usize;
    let mut run = 0usize;
    for ch in body.chars() {
        if ch == '`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat((max_run + 1).max(3));
    format!("{fence}text\n{body}\n{fence}")
}

impl Desktop {
    fn background_scene(&self, colors: Palette, content: gpui::Div) -> AnyElement {
        let mut scene = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(colors.page));
        if let Some(path) = self.wallpaper_display.as_ref().or(self.wallpaper.as_ref()) {
            scene = scene.child(
                img(path.clone())
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            );
        }
        scene
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(rgb(colors.page).alpha(
                        self.settings
                            .appearance
                            .backdrop_opacity(self.wallpaper.is_some()),
                    )),
            )
            .child(content.relative())
            .into_any_element()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TodoItem {
    pub(super) text: String,
    pub(super) completed: bool,
    pub(super) in_progress: bool,
}

pub(super) fn latest_todo_items(
    entries: &[Arc<paseo_native_protocol::TimelineEntry>],
) -> Vec<TodoItem> {
    let mut seen_user_message = false;
    for entry in entries.iter().rev() {
        match text(&entry.item, "type") {
            "user_message" => seen_user_message = true,
            "todo" => {
                let items = parse_todo_items(&entry.item);
                if seen_user_message && items.iter().all(|item| item.completed) {
                    return Vec::new();
                }
                return items;
            }
            _ => {}
        }
    }
    Vec::new()
}

pub(super) fn parse_todo_items(item: &Value) -> Vec<TodoItem> {
    item.get("items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| {
                    let label = entry
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())?;
                    let status = entry.get("status").and_then(Value::as_str).unwrap_or("");
                    let completed =
                        entry.get("completed").and_then(Value::as_bool) == Some(true)
                            || status == "completed";
                    let in_progress = !completed && status == "in_progress";
                    Some(TodoItem {
                        text: label.to_string(),
                        completed,
                        in_progress,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn format_todo_title(items: &[TodoItem]) -> String {
    let total = items.len();
    if total == 0 {
        return "任务清单 · 空".into();
    }
    let completed = items.iter().filter(|i| i.completed).count();
    if let Some(active) = items.iter().find(|i| i.in_progress) {
        format!("任务清单 ({completed}/{total}) · {}", active.text)
    } else if completed == total {
        format!("任务清单 · 已完成 {completed}/{total}")
    } else {
        format!("任务清单 ({completed}/{total})")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TodoActivityKind {
    Added,
    Completed,
    Started,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TodoActivityLine {
    kind: TodoActivityKind,
    text: String,
}

fn todo_activity_diff(
    entries: &[Arc<paseo_native_protocol::TimelineEntry>],
    index: usize,
    current: &[TodoItem],
) -> Vec<TodoActivityLine> {
    if current.is_empty() {
        return Vec::new();
    }
    let previous = entries[..index]
        .iter()
        .rev()
        .take_while(|e| !matches!(text(&e.item, "type"), "user_message" | "provider_switch"))
        .find(|e| text(&e.item, "type") == "todo")
        .map(|e| parse_todo_items(&e.item))
        .unwrap_or_default();

    let mut lines = Vec::new();
    if previous.is_empty() {
        for item in current {
            let kind = if item.completed {
                TodoActivityKind::Completed
            } else {
                TodoActivityKind::Added
            };
            lines.push(TodoActivityLine {
                kind,
                text: item.text.clone(),
            });
        }
        return lines;
    }

    for item in current {
        match previous.iter().find(|p| p.text == item.text) {
            None => lines.push(TodoActivityLine {
                kind: TodoActivityKind::Added,
                text: item.text.clone(),
            }),
            Some(prev) => {
                if item.completed && !prev.completed {
                    lines.push(TodoActivityLine {
                        kind: TodoActivityKind::Completed,
                        text: item.text.clone(),
                    });
                } else if item.in_progress && !prev.in_progress {
                    lines.push(TodoActivityLine {
                        kind: TodoActivityKind::Started,
                        text: item.text.clone(),
                    });
                }
            }
        }
    }
    lines
}

fn format_todo_markdown(items: &[TodoItem]) -> String {
    if items.is_empty() {
        return String::new();
    }
    items
        .iter()
        .map(|item| {
            let mark = if item.completed {
                "[x]"
            } else if item.in_progress {
                "[-]"
            } else {
                "[ ]"
            };
            format!("- {mark} {}", item.text)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn render_todo_list(items: &[TodoItem], colors: Palette) -> AnyElement {
    if items.is_empty() {
        return div()
            .px_2()
            .pb_1()
            .text_color(rgb(colors.muted))
            .child("暂无任务项")
            .into_any_element();
    }
    div()
        .flex()
        .flex_col()
        .gap_1()
        .px_2()
        .pb_1()
        .children(items.iter().map(|item| {
            let (glyph, glyph_color, text_color) = if item.completed {
                ("✓", colors.success, colors.muted)
            } else if item.in_progress {
                ("◉", colors.accent, colors.text)
            } else {
                ("○", colors.subtle, colors.text)
            };
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(
                    div()
                        .w(px(14.))
                        .flex_shrink_0()
                        .text_color(rgb(glyph_color))
                        .child(glyph),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(rgb(text_color))
                        .when(item.completed, |d| d.line_through())
                        .child(item.text.clone()),
                )
        }))
        .into_any_element()
}

#[cfg(test)]
mod todo_tests {
    use super::{
        TodoItem, format_todo_markdown, format_todo_title, latest_todo_items, parse_todo_items,
    };
    use paseo_native_protocol::{TimelineEntry, json};
    use std::sync::Arc;

    #[test]
    fn latest_todo_items_uses_most_recent_todo_entry() {
        let entries = vec![
            Arc::new(TimelineEntry {
                item: json!({
                    "type": "todo",
                    "items": [{ "text": "旧任务", "completed": false, "status": "in_progress" }]
                }),
                seq_start: 1,
                seq_end: 1,
                timestamp: String::new(),
                turn_id: None,
            }),
            Arc::new(TimelineEntry {
                item: json!({ "type": "assistant_message", "text": "working" }),
                seq_start: 2,
                seq_end: 2,
                timestamp: String::new(),
                turn_id: None,
            }),
            Arc::new(TimelineEntry {
                item: json!({
                    "type": "todo",
                    "items": [
                        { "text": "任务一", "completed": true, "status": "completed" },
                        { "text": "任务二", "completed": false, "status": "in_progress" }
                    ]
                }),
                seq_start: 3,
                seq_end: 3,
                timestamp: String::new(),
                turn_id: None,
            }),
        ];
        let latest = latest_todo_items(&entries);
        assert_eq!(latest.len(), 2);
        assert_eq!(latest[0].text, "任务一");
        assert!(latest[0].completed);
        assert_eq!(latest[1].text, "任务二");
        assert!(latest[1].in_progress);
    }

    #[test]
    fn latest_todo_items_hides_completed_list_after_next_user_turn() {
        let completed_todo = Arc::new(TimelineEntry {
            item: json!({
                "type": "todo",
                "items": [
                    { "text": "步骤一", "completed": true, "status": "completed" },
                    { "text": "步骤二", "completed": true, "status": "completed" }
                ]
            }),
            seq_start: 1,
            seq_end: 1,
            timestamp: String::new(),
            turn_id: None,
        });
        assert_eq!(latest_todo_items(&[completed_todo.clone()]).len(), 2);

        let next_user = Arc::new(TimelineEntry {
            item: json!({ "type": "user_message", "text": "下一轮问题" }),
            seq_start: 2,
            seq_end: 2,
            timestamp: String::new(),
            turn_id: None,
        });
        assert!(latest_todo_items(&[completed_todo, next_user]).is_empty());
    }

    #[test]
    fn todo_activity_diff_emits_added_completed_and_started_lines() {
        use super::{TodoActivityKind, TodoActivityLine, todo_activity_diff};
        let first = Arc::new(TimelineEntry {
            item: json!({
                "type": "todo",
                "items": [
                    { "text": "任务A", "completed": false, "status": "in_progress" },
                    { "text": "任务B", "completed": false, "status": "pending" }
                ]
            }),
            seq_start: 1,
            seq_end: 1,
            timestamp: String::new(),
            turn_id: None,
        });
        let second = Arc::new(TimelineEntry {
            item: json!({
                "type": "todo",
                "items": [
                    { "text": "任务A", "completed": true, "status": "completed" },
                    { "text": "任务B", "completed": false, "status": "in_progress" }
                ]
            }),
            seq_start: 2,
            seq_end: 2,
            timestamp: String::new(),
            turn_id: None,
        });
        let entries = vec![first, second];
        let first_items = parse_todo_items(&entries[0].item);
        let second_items = parse_todo_items(&entries[1].item);
        assert_eq!(
            todo_activity_diff(&entries, 0, &first_items),
            vec![
                TodoActivityLine {
                    kind: TodoActivityKind::Added,
                    text: "任务A".into(),
                },
                TodoActivityLine {
                    kind: TodoActivityKind::Added,
                    text: "任务B".into(),
                },
            ]
        );
        assert_eq!(
            todo_activity_diff(&entries, 1, &second_items),
            vec![
                TodoActivityLine {
                    kind: TodoActivityKind::Completed,
                    text: "任务A".into(),
                },
                TodoActivityLine {
                    kind: TodoActivityKind::Started,
                    text: "任务B".into(),
                },
            ]
        );
    }

    #[test]
    fn parses_and_formats_todo_items_compactly() {
        let item = json!({
            "type": "todo",
            "items": [
                { "text": "步骤一", "completed": true, "status": "completed" },
                { "text": "步骤二", "completed": false, "status": "in_progress" },
                { "text": "步骤三", "completed": false, "status": "pending" }
            ]
        });
        let parsed = parse_todo_items(&item);
        assert_eq!(
            parsed,
            vec![
                TodoItem { text: "步骤一".into(), completed: true, in_progress: false },
                TodoItem { text: "步骤二".into(), completed: false, in_progress: true },
                TodoItem { text: "步骤三".into(), completed: false, in_progress: false },
            ]
        );
        assert_eq!(format_todo_title(&parsed), "任务清单 (1/3) · 步骤二");
        assert_eq!(
            format_todo_markdown(&parsed),
            "- [x] 步骤一\n- [-] 步骤二\n- [ ] 步骤三"
        );
    }

    #[test]
    fn preserve_user_line_breaks_keeps_single_newlines_and_code_fences() {
        assert_eq!(
            super::preserve_user_line_breaks("第一行\n第二行\r\n第三行"),
            "第一行  \n第二行  \n第三行"
        );
        assert_eq!(
            super::preserve_user_line_breaks("第一段\n\n第二段\n续行"),
            "第一段\n\n第二段  \n续行"
        );
        assert_eq!(
            super::preserve_user_line_breaks("说明\n```rust\nlet a = 1;\nlet b = 2;\n```\n结尾"),
            "说明  \n```rust\nlet a = 1;\nlet b = 2;\n```  \n结尾"
        );
    }
}

fn preserve_user_line_breaks(input: &str) -> String {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut out = String::with_capacity(normalized.len() + lines.len() * 2);
    let mut in_fence: Option<char> = None;
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let toggled_fence = if let Some(ch) = in_fence {
            if trimmed.starts_with(if ch == '`' { "```" } else { "~~~" }) {
                in_fence = None;
                true
            } else {
                false
            }
        } else if trimmed.starts_with("```") {
            in_fence = Some('`');
            true
        } else if trimmed.starts_with("~~~") {
            in_fence = Some('~');
            true
        } else {
            false
        };
        out.push_str(line);
        if idx + 1 < lines.len() {
            let next_non_empty = !lines[idx + 1].trim().is_empty();
            let this_non_empty = !line.trim().is_empty();
            if in_fence.is_none()
                && !toggled_fence
                && this_non_empty
                && next_non_empty
                && !line.ends_with("  ")
            {
                out.push_str("  ");
            } else if toggled_fence && in_fence.is_none() && next_non_empty {
                out.push_str("  ");
            }
            out.push('\n');
        }
    }
    out
}
