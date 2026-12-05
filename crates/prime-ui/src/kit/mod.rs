//! GPUI elements for the plan #28 parity components, drawn from the same
//! `prime_ui_core::parity` models as the Dioxus views. Elements are `RenderOnce`; buttons report
//! through one [`Act`] callback with a short action id (`"confirm"`, `"cancel"`, …) so a host can
//! route them to the model without one closure per button.
#![cfg_attr(not(ui_full), allow(dead_code, unused_imports))]

use std::rc::Rc;

use gpui::{
    App, ElementId, FontWeight, Hsla, IntoElement, ParentElement, SharedString, Styled, Window,
    div, prelude::*, px,
};
use prime_ui_tokens::{ColorRole, Theme};

use crate::hsla;

#[cfg(ui_full)]
#[rustfmt::skip]
mod agentscr;
#[cfg(ui_full)]
#[rustfmt::skip]
mod agentsfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod answers;
mod approvals;
#[cfg(ui_full)]
#[rustfmt::skip]
mod apps;
#[cfg(ui_full)]
#[rustfmt::skip]
mod arcscr;
#[cfg(ui_full)]
#[rustfmt::skip]
mod arcscr2;
#[cfg(ui_full)]
#[rustfmt::skip]
mod arcscr3;
#[cfg(ui_full)]
#[rustfmt::skip]
mod arcscr4;
#[cfg(ui_full)]
#[rustfmt::skip]
mod attachfid;
mod autonomyfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod awayfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod buildscr;
mod chatfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod chatscr;
#[cfg(ui_full)]
#[rustfmt::skip]
mod cmdboard;
#[cfg(ui_full)]
#[rustfmt::skip]
mod cmdstudio;
mod collabfid;
mod costfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod courier;
mod crewfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod ctxefffid;
mod ctxmapfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod ctxvisfid;
mod cursorsfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod delegatefid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod difftlfid;
mod dtreefid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod efflistfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod effpillfid;
mod fallbackfid;
mod fanfid;
mod fidelity;
mod fields;
#[cfg(ui_full)]
#[rustfmt::skip]
mod fleetwin;
#[cfg(ui_full)]
#[rustfmt::skip]
mod gooeyfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod graphfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod halochat;
#[cfg(ui_full)]
#[rustfmt::skip]
mod handofffid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod hangar;
#[cfg(ui_full)]
#[rustfmt::skip]
mod home;
mod ime;
mod judgefid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod lanesfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod ledgerfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod memoryfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod merge;
#[cfg(ui_full)]
#[rustfmt::skip]
mod modeleffid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod monitorfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod nozzlefid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod onbscr;
#[cfg(ui_full)]
#[rustfmt::skip]
mod opsscr;
#[cfg(ui_full)]
#[rustfmt::skip]
mod parallelfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod pilotpanel;
#[cfg(ui_full)]
#[rustfmt::skip]
mod planfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod previewdesk;
#[cfg(ui_full)]
#[rustfmt::skip]
mod queuefid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod ratefid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod reasonfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod recapfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod repodesk;
mod review;
#[cfg(ui_full)]
#[rustfmt::skip]
mod rootfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod rulerfid;
mod run;
#[cfg(ui_full)]
#[rustfmt::skip]
mod runningfid;
mod schedfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod screens2fid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod screensfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod screenview;
#[cfg(ui_full)]
#[rustfmt::skip]
mod seqfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod setscr;
#[cfg(ui_full)]
#[rustfmt::skip]
mod setscr2;
#[cfg(ui_full)]
#[rustfmt::skip]
mod stairsfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod storagefid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod tabstack;
#[cfg(ui_full)]
#[rustfmt::skip]
mod taskdeck;
mod text;
#[cfg(ui_full)]
#[rustfmt::skip]
mod themefid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod threadbar;
mod toolmapfid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod tools;
mod tracefid;
#[cfg(ui_full)]
#[rustfmt::skip]
mod workscr;
#[cfg(ui_full)]
#[rustfmt::skip]
mod wscoder;

#[cfg(ui_full)]
pub use agentscr::{ActivityEl, AgentThreadEl, InboxBoardEl, InboxScreenEl, MemoryEl, TasksEl};
#[cfg(ui_full)]
pub use agentsfid::{FindingsFeedEl, TaskInboxEl};
#[cfg(ui_full)]
pub use answers::{
    AnswerCardEl, CitedAnswerEl, MessageActionsEl, ThinkingPanelEl, ThinkingPillEl,
    WritingAssistantEl,
};
#[cfg(ui_full)]
pub use approvals::{
    AgentApprovalsEl, ApprovalGatesEl, HoldConfirmEl, InlineConfirmEl, PermissionRequestEl,
};
pub use approvals::{ApprovalPagerEl, ConfirmPopoverEl};
#[cfg(ui_full)]
pub use apps::{AgentApp, AgentAppView, Live, Own};
#[cfg(ui_full)]
pub use arcscr::{
    ArcDrag, GanttTimelineEl, KanbanBoardEl, MetricsDashboardEl, ProjectBoardEl, TeamDirectoryEl,
};
#[cfg(ui_full)]
pub use arcscr2::{
    HelpCenterEl, InboxTriageEl, MonthCalendarEl, SupportConversationEl, WeekCalendarEl,
};
#[cfg(ui_full)]
pub use arcscr3::{InvoiceDeskEl, ProductDetailEl, ProductListEl, SignInSplitEl, TradingDeskEl};
#[cfg(ui_full)]
pub use arcscr4::{
    AdminOverviewEl, AgentToolCallsEl, ApiKeysWebhooksEl, AuditLogEl, BillingUsageEl,
    MembersRolesEl, StatusBoardEl,
};
#[cfg(ui_full)]
pub use attachfid::{AttachmentChipsEl, DropLanesEl, PolaroidStackEl, UploadDropzoneEl};
pub use autonomyfid::AutonomyLevelsEl;
#[cfg(ui_full)]
pub use awayfid::ReturnBriefEl;
#[cfg(ui_full)]
pub use buildscr::EvalsEl;
pub use chatfid::{AgentRunPanelEl, ModelPickerMenuEl};
#[cfg(ui_full)]
pub use chatscr::{
    ChatAgentsEl, ChatOverviewEl, ChatProgressEl, ChatRailEl, ChatRunEl, ChatStartEl,
};
#[cfg(ui_full)]
pub use cmdboard::CommandBoardEl;
#[cfg(ui_full)]
pub use cmdstudio::{CommandCenterEl, SessionStudioEl};
pub use collabfid::CrewChatEl;
pub use costfid::SpendBreakdownEl;
#[cfg(ui_full)]
pub use courier::CourierEl;
pub use crewfid::CrewTreeEl;
#[cfg(ui_full)]
pub use ctxefffid::ContextEffortMenuEl;
pub use ctxmapfid::ContextTreemapEl;
#[cfg(ui_full)]
pub use ctxvisfid::{ContextBarEl, ContextBreakdownEl, ContextStackEl, ContextTideEl};
pub use cursorsfid::PresenceCursorsEl;
#[cfg(ui_full)]
pub use delegatefid::AssignBoardEl;
#[cfg(ui_full)]
pub use difftlfid::DiffTimelineRunEl;
pub use dtreefid::DecisionTreeEl;
#[cfg(ui_full)]
pub use efflistfid::EffortListEl;
#[cfg(ui_full)]
pub use effpillfid::EffortPillEl;
pub use fallbackfid::FallbackChainEl;
pub use fanfid::TaskGridEl;
#[cfg(ui_full)]
pub use fidelity::{AgentCommentThreadEl, CommentsPanelEl, ThreadMsg};
pub use fidelity::{ChatComposerEl, file_badge};
#[cfg(ui_full)]
pub use fields::{
    AiComposerEl, AvatarUploadEl, ContextFieldEl, ContextGridEl, GaugeEl, ModelPillEl,
    NumberFieldEl, RichTextEl, RubberSliderEl, ScrubInputEl, SplitBarEl, UnfoldSelectEl,
    UsageMeterEl,
};
pub use fields::{FileDropzoneEl, ModelMenuEl, Pick, RunControlsEl};
#[cfg(ui_full)]
pub use fleetwin::FleetWindowEl;
#[cfg(ui_full)]
pub use gooeyfid::{
    GooeyAttachMenuEl, GooeyComposerEl, GooeyModelMenuEl, LiquidDropsEl, LiquidTabsEl,
};
#[cfg(ui_full)]
pub use graphfid::ToolNetworkEl;
#[cfg(ui_full)]
pub use halochat::HaloChatEl;
#[cfg(ui_full)]
pub use handofffid::RelayTrailEl;
#[cfg(ui_full)]
pub use hangar::HangarEl;
#[cfg(ui_full)]
pub use home::{
    ActivityHeatmapEl, ActivityHomeEl, AttachmentStripEl, DocGridEl, ExperimentGridEl,
    PollingCostEl, RunModeMenuEl, ThreadListEl, TokenUsageChartEl,
};
pub use ime::{ImeEvent, ImeInput, bind_ime_keys};
pub use judgefid::ModelKnockoutEl;
#[cfg(ui_full)]
pub use lanesfid::LiveLanesEl;
#[cfg(ui_full)]
pub use ledgerfid::ChangeLedgerEl;
#[cfg(ui_full)]
pub use memoryfid::MemoryPanelEl;
#[cfg(ui_full)]
pub use merge::{ConflictRadarEl, MergeAct, MergeConflictEl, RadarAct};
#[cfg(ui_full)]
pub use modeleffid::ModelEffortMenuEl;
#[cfg(ui_full)]
pub use monitorfid::RunMonitorEl;
#[cfg(ui_full)]
pub use nozzlefid::NozzleSliderEl;
#[cfg(ui_full)]
pub use onbscr::{OnboardingBrandEl, OnboardingReadyEl, OnboardingToneEl, OnboardingWebsiteEl};
#[cfg(ui_full)]
pub use opsscr::{AgentsEl, PermissionsEl, RunDetailEl, SchedulesEl, SkillsEl, UsageEl};
#[cfg(ui_full)]
pub use parallelfid::AttemptRaceEl;
#[cfg(ui_full)]
pub use pilotpanel::PilotPanelEl;
#[cfg(ui_full)]
pub use planfid::PlanVsActualEl;
#[cfg(ui_full)]
pub use previewdesk::PreviewDeskEl;
#[cfg(ui_full)]
pub use queuefid::JobQueueEl;
#[cfg(ui_full)]
pub use ratefid::LoadPlannerEl;
#[cfg(ui_full)]
pub use reasonfid::ReasoningPanelEl;
#[cfg(ui_full)]
pub use recapfid::OvernightRecapEl;
#[cfg(ui_full)]
pub use repodesk::RepoDeskEl;
#[cfg(ui_full)]
pub use review::{
    AiInlineEditEl, ChangeSummaryEl, CommentThreadEl, DiffTableEl, ImageCompareEl, ReviewCardEl,
    ReviewCenterEl,
};
pub use review::{CodeSuggestionEl, DiffTimelineEl, DiffViewerEl, HunkAct, IdAct, InlineDiffEl};
#[cfg(ui_full)]
pub use rootfid::RootCauseTreeEl;
#[cfg(ui_full)]
pub use rulerfid::EffortRulerEl;
#[cfg(ui_full)]
pub use run::{
    ActivityFeedEl, AgentPlanEl, AgentRunEl, AgentStatusEl, AgentTreeEl, BreakdownEl, ChecklistEl,
    CountdownEl, CounterEl, FleetEl, OrchestratorEl, ReadinessEl, TaskRowsEl, TreeTableEl,
};
pub use run::{AgentTrailEl, FlowStepperEl};
#[cfg(ui_full)]
pub use runningfid::ActivityPillEl;
pub use schedfid::ScheduledRunsEl;
#[cfg(ui_full)]
pub use screens2fid::OrchestrationEl;
#[cfg(ui_full)]
pub use screensfid::{
    AccountMenuEl, ScreenRailEl, ScreenShellEl, ScreenStageEl, SettingsEl, WorkflowEl,
};
#[cfg(ui_full)]
pub use screenview::{ScreenView, screen_element};
#[cfg(ui_full)]
pub use seqfid::SequenceDiagramEl;
#[cfg(ui_full)]
pub use setscr::{
    BillingSettingsEl, GeneralSettingsEl, MembersSettingsEl, ModelsSettingsEl,
    NotificationsSettingsEl, OnboardingSettingsEl, PreferencesSettingsEl, PrivacySettingsEl,
    ProfileSettingsEl, SecuritySettingsEl,
};
#[cfg(ui_full)]
pub use stairsfid::EffortStairsEl;
#[cfg(ui_full)]
pub use storagefid::{StorageCleanupEl, StorageForecastEl, StorageMeterEl, StorageWaffleEl};
#[cfg(ui_full)]
pub use tabstack::TabstackEl;
#[cfg(ui_full)]
pub use taskdeck::{
    TaskdeckBoardEl, TaskdeckPluginsEl, TaskdeckScheduledEl, TaskdeckSitesEl, TaskdeckStartEl,
    TaskdeckTaskEl,
};
#[cfg(ui_full)]
pub use text::ThinkingLoaderEl;
#[cfg(ui_full)]
pub use text::{LoadingStateEl, ShimmerEl, SlotTextEl};
#[cfg(ui_full)]
pub use themefid::{
    AccentDensityEl, AppIconPickerEl, BackgroundPickerEl, DisplayComfortEl, LightPlaygroundEl,
    ThemeGridEl, ThemeScheduleEl, ThemeSplitEl, TypeScaleEl,
};
#[cfg(ui_full)]
pub use threadbar::ThreadbarEl;
pub use toolmapfid::ToolReachEl;
#[cfg(ui_full)]
pub use tools::{
    ExpandableCardEl, JsonViewerEl, LinkUnfurlEl, ToolCallCardEl, ToolCallEl, ToolChipsEl,
};
pub use tracefid::TraceWaterfallEl;
#[cfg(ui_full)]
pub use workscr::{AnalyticsEl, CrmEl, FolderDetailEl, FoldersEl, IntegrationsEl, KanbanEl};
#[cfg(ui_full)]
pub use wscoder::WorkspaceCoderEl;

/// Button callback: the action id and the window.
pub type Act = Rc<dyn Fn(&'static str, &mut Window, &mut App)>;

pub(crate) fn c(t: &Theme, r: ColorRole) -> Hsla {
    hsla(t.color(r))
}

pub(crate) fn alpha(mut h: Hsla, a: f32) -> Hsla {
    h.a *= a;
    h
}

/// Visual weight of a kit button.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Weight {
    Quiet,
    Plain,
    Primary,
    Danger,
}

/// A 30 px button that reports `action` through `act`.
pub(crate) fn button(
    t: &'static Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    w: Weight,
    action: &'static str,
    act: Option<Act>,
) -> impl IntoElement {
    let (bg, fg, border) = match w {
        Weight::Quiet => (
            alpha(c(t, ColorRole::BgBase), 0.0),
            c(t, ColorRole::FgMuted),
            None,
        ),
        Weight::Plain => (
            c(t, ColorRole::SurfaceRaised),
            c(t, ColorRole::FgDefault),
            Some(c(t, ColorRole::BorderDefault)),
        ),
        Weight::Primary => (c(t, ColorRole::FgDefault), c(t, ColorRole::BgBase), None),
        Weight::Danger => (
            c(t, ColorRole::StatusDangerFg),
            c(t, ColorRole::FgOnAccent),
            None,
        ),
    };
    div()
        .id(id.into())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(30.))
        .px(px(12.))
        .rounded(px(8.))
        .bg(bg)
        .text_color(fg)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .when_some(border, |d, b| d.border_1().border_color(b))
        .hover(move |s| s.opacity(0.9))
        .child(label.into())
        .when_some(act, move |d, f| {
            d.on_click(move |_, win, cx| f(action, win, cx))
        })
}

/// A small pill tag.
pub(crate) fn tag(
    t: &'static Theme,
    text: impl Into<SharedString>,
    role: Option<ColorRole>,
) -> impl IntoElement {
    let fg = c(t, role.unwrap_or(ColorRole::FgMuted));
    div()
        .flex_none()
        .h(px(18.))
        .px(px(6.))
        .rounded(px(999.))
        .border_1()
        .border_color(alpha(fg, 0.45))
        .text_color(fg)
        .text_size(px(10.5))
        .flex()
        .items_center()
        .child(text.into())
}

/// A card surface.
pub(crate) fn card(t: &'static Theme) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(9.))
        .p(px(14.))
        .rounded(px(12.))
        .border_1()
        .border_color(c(t, ColorRole::BorderDefault))
        .bg(c(t, ColorRole::SurfaceRaised))
        .text_color(c(t, ColorRole::FgDefault))
        .text_size(px(13.))
}

/// Muted text.
pub(crate) fn muted(t: &'static Theme, s: impl Into<SharedString>) -> impl IntoElement {
    div()
        .text_color(c(t, ColorRole::FgMuted))
        .text_size(px(12.5))
        .child(s.into())
}

// Extended components of this module.
#[cfg(ui_full)]
#[rustfmt::skip]
mod pro;
#[cfg(ui_full)]
#[allow(unused_imports)]
pub use pro::*;
