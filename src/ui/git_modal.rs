//! Read-only Git Inspector modal showing a focused commit graph and side-by-side diffs.

use std::path::PathBuf;

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, px, relative, rgb, rgba,
};

use crate::models::{
    DiffLineKind, FileDiff, GitDiffSource, GitGraphNode, GitGraphSnapshot, GitStatus,
    SideBySideRow,
};
use crate::services::preferences::AppPreferences;
use crate::terminal::view::default_mono_font;
use crate::theme::Theme;
use crate::ui::main_window::TrimdeckWindow;

/// Rotating lane colors for commit graph rails.
const LANE_COLORS: [u32; 6] = [
    0x5cd6cc, // teal
    0x74a8f8, // blue
    0xb197fc, // purple
    0xeab05c, // amber
    0x6bd49c, // green
    0xf26d7d, // rose
];

const LANE_WIDTH: f32 = 14.0;
const GRAPH_ROW_HEIGHT: f32 = 44.0;

/// Active diff comparison mode inside the Git Inspector modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitDiffMode {
    /// Compare `merge-base(HEAD, base)..HEAD`.
    BranchVsBase,
    /// Compare staged and unstaged tracked working-tree changes against `HEAD`.
    WorkingTree,
    /// Inspect the diff introduced by a single selected commit.
    Commit(String),
}

/// Pure, UI-framework-independent state for the Git Inspector modal.
#[derive(Debug, Clone)]
pub struct GitModalState {
    pub open: bool,
    pub request_id: u64,
    pub diff_request_id: u64,
    pub workspace_dir: Option<PathBuf>,
    pub preferred_base: Option<String>,
    pub base_menu_open: bool,
    pub graph: Option<GitGraphSnapshot>,
    pub graph_loading: bool,
    pub graph_error: Option<String>,
    pub diff_mode: GitDiffMode,
    pub selected_commit_hash: Option<String>,
    pub selected_file_idx: usize,
    pub diffs: Vec<FileDiff>,
    pub diff_loading: bool,
    pub diff_error: Option<String>,
    pub graph_collapsed: bool,
    pub files_collapsed: bool,
}

impl Default for GitModalState {
    fn default() -> Self {
        Self::new()
    }
}

impl GitModalState {
    /// Creates a closed modal state with empty graph and diff data.
    pub fn new() -> Self {
        Self {
            open: false,
            request_id: 0,
            diff_request_id: 0,
            workspace_dir: None,
            preferred_base: None,
            base_menu_open: false,
            graph: None,
            graph_loading: false,
            graph_error: None,
            diff_mode: GitDiffMode::BranchVsBase,
            selected_commit_hash: None,
            selected_file_idx: 0,
            diffs: Vec::new(),
            diff_loading: false,
            diff_error: None,
            graph_collapsed: false,
            files_collapsed: false,
        }
    }

    /// Opens the modal for `dir`, resetting view state and returning a new graph request ID.
    pub fn open_for(&mut self, dir: Option<PathBuf>) -> u64 {
        if dir != self.workspace_dir {
            self.preferred_base = None;
        }
        self.open = true;
        self.workspace_dir = dir;
        self.graph = None;
        self.graph_error = None;
        self.diff_mode = GitDiffMode::BranchVsBase;
        self.reset_diff_state();
        self.begin_refresh()
    }

    /// Closes the modal and invalidates any in-flight background requests.
    pub fn close(&mut self) {
        self.open = false;
        self.base_menu_open = false;
        self.graph_loading = false;
        self.diff_loading = false;
        self.request_id = self.request_id.wrapping_add(1);
        self.diff_request_id = self.diff_request_id.wrapping_add(1);
    }

    /// Toggles the base-branch selector dropdown in the modal header.
    pub fn toggle_base_menu(&mut self) {
        if self.open {
            self.base_menu_open = !self.base_menu_open;
        }
    }

    /// Closes the base-branch selector dropdown if it is open.
    pub fn close_base_menu(&mut self) {
        self.base_menu_open = false;
    }

    /// Toggles visibility of the left-hand commit graph column.
    pub fn toggle_graph_collapsed(&mut self) {
        self.base_menu_open = false;
        self.graph_collapsed = !self.graph_collapsed;
    }

    /// Toggles visibility of the changed-files sidebar column.
    pub fn toggle_files_collapsed(&mut self) {
        self.base_menu_open = false;
        self.files_collapsed = !self.files_collapsed;
    }

    /// Returns deduplicated local and `origin/*` base-branch candidates.
    ///
    /// Excludes empty labels, `"HEAD"`, `"origin"`, `"origin/HEAD"`, and the
    /// current branch name when `HEAD` is not detached so the dropdown never
    /// duplicates the active branch.
    pub fn base_branch_candidates(&self) -> Vec<String> {
        let Some(graph) = self.graph.as_ref() else {
            return Vec::new();
        };
        let current = (!graph.is_detached).then_some(graph.current_branch.as_str());
        let mut seen = std::collections::HashSet::with_capacity(graph.available_branches.len());
        let mut candidates = Vec::new();
        for branch in &graph.available_branches {
            let trimmed = branch.trim();
            if trimmed.is_empty()
                || matches!(trimmed, "HEAD" | "origin" | "origin/HEAD")
                || current == Some(trimmed)
                || !seen.insert(trimmed)
            {
                continue;
            }
            candidates.push(trimmed.to_string());
        }
        candidates
    }

    /// Selects a new base branch, resets commit selection, invalidates stale diffs,
    /// and returns a fresh graph refresh request ID.
    pub fn set_preferred_base(&mut self, base: String) -> Option<u64> {
        if !self.open {
            return None;
        }
        let trimmed = base.trim();
        if trimmed.is_empty() {
            return None;
        }
        self.preferred_base = Some(trimmed.to_string());
        if matches!(self.diff_mode, GitDiffMode::Commit(_)) {
            self.diff_mode = GitDiffMode::BranchVsBase;
        }
        self.reset_diff_state();
        Some(self.begin_refresh())
    }

    fn reset_diff_state(&mut self) {
        self.base_menu_open = false;
        self.selected_commit_hash = None;
        self.selected_file_idx = 0;
        self.diffs.clear();
        self.diff_error = None;
        self.diff_loading = false;
        self.diff_request_id = self.diff_request_id.wrapping_add(1);
    }

    /// Marks the graph as loading and returns a new monotonic request ID.
    pub fn begin_refresh(&mut self) -> u64 {
        self.base_menu_open = false;
        self.request_id = self.request_id.wrapping_add(1);
        self.graph_loading = true;
        self.graph_error = None;
        self.request_id
    }

    /// Applies a graph inspection result if `req_id` matches the latest request.
    ///
    /// Returns `true` if applied, or `false` if the response was stale and dropped.
    pub fn apply_graph_result(
        &mut self,
        req_id: u64,
        result: Result<GitGraphSnapshot, String>,
    ) -> bool {
        if !self.open || req_id != self.request_id {
            return false;
        }
        self.graph_loading = false;
        match result {
            Ok(snapshot) => {
                self.graph = Some(snapshot);
                self.graph_error = None;
            }
            Err(err) => {
                self.graph = None;
                self.graph_error = Some(err);
                self.diffs.clear();
                self.diff_error = None;
                self.diff_loading = false;
            }
        }
        true
    }

    /// Switches to inspecting a specific commit hash and returns a new diff request.
    pub fn select_commit(&mut self, hash: String) -> Option<(u64, GitDiffSource)> {
        if !self.open {
            return None;
        }
        self.base_menu_open = false;
        self.diff_mode = GitDiffMode::Commit(hash.clone());
        self.selected_commit_hash = Some(hash.clone());
        Some(self.begin_diff(GitDiffSource::Commit { hash }))
    }

    /// Moves the selected commit forward (`delta > 0`) or backward (`delta < 0`) in the graph.
    pub fn step_commit(&mut self, delta: isize) -> Option<(u64, GitDiffSource)> {
        if !self.open {
            return None;
        }
        let nodes = &self.graph.as_ref()?.nodes;
        if nodes.is_empty() {
            return None;
        }
        let current_idx = self
            .selected_commit_hash
            .as_deref()
            .and_then(|hash| nodes.iter().position(|n| n.commit.hash == hash))
            .unwrap_or(0);
        let max_idx = nodes.len() - 1;
        let next_idx = (current_idx as isize + delta).clamp(0, max_idx as isize) as usize;
        let hash = nodes[next_idx].commit.hash.clone();
        self.select_commit(hash)
    }

    /// Switches diff mode to `BranchVsBase` and returns a diff request if a base branch exists.
    pub fn set_diff_mode_branch_vs_base(&mut self) -> Option<(u64, GitDiffSource)> {
        if !self.open {
            return None;
        }
        self.base_menu_open = false;
        self.diff_mode = GitDiffMode::BranchVsBase;
        self.selected_commit_hash = None;
        let base = self.graph.as_ref()?.base_branch.clone()?;
        Some(self.begin_diff(GitDiffSource::BranchVsBase { base }))
    }

    /// Switches diff mode to `WorkingTree` and returns a diff request.
    pub fn set_diff_mode_working_tree(&mut self) -> Option<(u64, GitDiffSource)> {
        if !self.open {
            return None;
        }
        self.base_menu_open = false;
        self.diff_mode = GitDiffMode::WorkingTree;
        self.selected_commit_hash = None;
        Some(self.begin_diff(GitDiffSource::WorkingTree))
    }

    /// Builds the [`GitDiffSource`] matching the current mode and loaded graph snapshot.
    pub fn current_diff_source(&self) -> Option<GitDiffSource> {
        match &self.diff_mode {
            GitDiffMode::BranchVsBase => {
                let base = self.graph.as_ref()?.base_branch.clone()?;
                Some(GitDiffSource::BranchVsBase { base })
            }
            GitDiffMode::WorkingTree => Some(GitDiffSource::WorkingTree),
            GitDiffMode::Commit(hash) => Some(GitDiffSource::Commit { hash: hash.clone() }),
        }
    }

    /// Marks the diff view as loading for `source` and returns a monotonic diff request ID.
    pub fn begin_diff(&mut self, source: GitDiffSource) -> (u64, GitDiffSource) {
        self.diff_request_id = self.diff_request_id.wrapping_add(1);
        self.diff_loading = true;
        self.diff_error = None;
        self.selected_file_idx = 0;
        (self.diff_request_id, source)
    }

    /// Applies a diff result if `req_id` matches the latest diff request.
    ///
    /// Returns `true` if applied, or `false` if the response was stale and dropped.
    pub fn apply_diff_result(
        &mut self,
        req_id: u64,
        result: Result<Vec<FileDiff>, String>,
    ) -> bool {
        if !self.open || req_id != self.diff_request_id {
            return false;
        }
        self.diff_loading = false;
        match result {
            Ok(files) => {
                self.diffs = files;
                self.diff_error = None;
                self.selected_file_idx = if self.diffs.is_empty() {
                    0
                } else {
                    self.selected_file_idx.min(self.diffs.len() - 1)
                };
            }
            Err(err) => {
                self.diffs.clear();
                self.diff_error = Some(err);
                self.selected_file_idx = 0;
            }
        }
        true
    }

    /// Selects a changed file by index, clamping to available files.
    pub fn select_file(&mut self, idx: usize) {
        if self.diffs.is_empty() {
            self.selected_file_idx = 0;
        } else {
            self.selected_file_idx = idx.min(self.diffs.len() - 1);
        }
    }

    /// Returns the currently selected [`FileDiff`], if any.
    pub fn selected_file(&self) -> Option<&FileDiff> {
        self.diffs.get(self.selected_file_idx)
    }

    /// Returns the branch name or bare detached commit hash to copy from the loaded graph.
    pub fn active_copy_value(&self) -> Option<String> {
        let graph = self.graph.as_ref()?;
        let status = GitStatus {
            branch: graph.current_branch.clone(),
            dirty: false,
        };
        Some(status.copy_value())
    }
}

fn resolved_mono_font(prefs: &AppPreferences) -> String {
    let trimmed = prefs.font_family.trim();
    if trimmed.is_empty() {
        default_mono_font().to_string()
    } else {
        trimmed.to_string()
    }
}

fn lane_color(lane: usize) -> Hsla {
    rgb(LANE_COLORS[lane % LANE_COLORS.len()]).into()
}

/// Renders the centered read-only Git Inspector modal overlay.
pub fn render_git_modal(
    app: &TrimdeckWindow,
    cx: &mut Context<TrimdeckWindow>,
) -> impl IntoElement {
    let state = &app.git_modal;
    let copied = app.is_git_copy_feedback_active();

    let branch_label = state
        .graph
        .as_ref()
        .map(|g| g.current_branch.clone())
        .or_else(|| {
            app.active_workspace
                .and_then(|id| app.workspace_git.get(&id))
                .map(|g| g.branch.clone())
        })
        .unwrap_or_else(|| "Not a Git repo".to_string());

    let base_branch = state
        .graph
        .as_ref()
        .and_then(|g| g.base_branch.clone());
    let base_candidates = state.base_branch_candidates();
    let vs_base = state.graph.as_ref().and_then(|g| g.vs_base);
    let vs_origin = state.graph.as_ref().and_then(|g| g.vs_origin);

    let max_lane = state
        .graph
        .as_ref()
        .map(|g| {
            g.nodes
                .iter()
                .flat_map(|n| n.active_lanes.iter().copied().chain(std::iter::once(n.lane)))
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0);
    let graph_rail_width = ((max_lane + 1) as f32 * LANE_WIDTH + 10.0).clamp(24.0, 96.0);

    div()
        .id("git-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .justify_center()
        .items_center()
        .bg(rgba(0x00000088))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                this.close_git_modal(window, cx);
            }),
        )
        .child(
            div()
                .id("git-modal-card")
                .relative()
                .flex()
                .flex_col()
                .w(px(1240.0))
                .max_w(relative(0.95))
                .h(px(720.0))
                .max_h(relative(0.92))
                .rounded(px(10.0))
                .bg(Theme::chrome_bg())
                .border_1()
                .border_color(Theme::border())
                .shadow_lg()
                .overflow_hidden()
                .track_focus(&app.git_modal_focus)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        if this.git_modal.base_menu_open {
                            this.git_modal.close_base_menu();
                            cx.notify();
                        }
                    }),
                )
                .on_key_down(cx.listener(TrimdeckWindow::handle_git_modal_key_down))
                .child(render_header(
                    state,
                    &branch_label,
                    base_branch.as_deref(),
                    &base_candidates,
                    vs_base,
                    vs_origin,
                    copied,
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .when(!state.graph_collapsed, |el| {
                            el.child(render_graph_pane(state, graph_rail_width, cx))
                        })
                        .child(render_diff_pane(state, &resolved_mono_font(&app.preferences), cx)),
                )
                .when(state.base_menu_open && !base_candidates.is_empty(), |el| {
                    el.child(render_base_branch_menu(
                        &base_candidates,
                        base_branch.as_deref(),
                        cx,
                    ))
                }),
        )
}

fn render_header(
    state: &GitModalState,
    branch_label: &str,
    base_branch: Option<&str>,
    base_candidates: &[String],
    vs_base: Option<(usize, usize)>,
    vs_origin: Option<(usize, usize)>,
    copied: bool,
    cx: &mut Context<TrimdeckWindow>,
) -> impl IntoElement {
    let is_branch_mode = matches!(state.diff_mode, GitDiffMode::BranchVsBase);
    let is_working_mode = matches!(state.diff_mode, GitDiffMode::WorkingTree);

    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .px(px(14.0))
        .py(px(10.0))
        .border_b_1()
        .border_color(Theme::border())
        .bg(Theme::sidebar_bg())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Theme::text_primary())
                        .child("Git Inspector"),
                )
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .bg(Theme::surface_active())
                        .text_xs()
                        .text_color(Theme::accent())
                        .truncate()
                        .child(branch_label.to_string()),
                )
                .when(state.graph.is_some(), |el| {
                    el.child(
                        div()
                            .id("git-modal-copy-branch")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(Theme::border())
                            .text_xs()
                            .text_color(if copied {
                                Theme::accent()
                            } else {
                                Theme::text_secondary()
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(Theme::surface_hover()))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.copy_git_modal_branch(cx);
                                }),
                            )
                            .child(if copied { "Copied!" } else { "Copy" }),
                    )
                })
                .when(
                    state.graph.is_some() && !base_candidates.is_empty(),
                    |el| {
                        let base_label = base_branch.unwrap_or("select base");
                        let trigger_label = match vs_base {
                            Some((ahead, behind)) => format!("base: {base_label} +{ahead} -{behind} ▾"),
                            None => format!("base: {base_label} ▾"),
                        };
                        el.child(
                            div()
                                .id("git-base-switcher")
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(if state.base_menu_open {
                                    Theme::surface_active()
                                } else {
                                    Theme::chrome_bg()
                                })
                                .border_1()
                                .border_color(if state.base_menu_open {
                                    Theme::accent()
                                } else {
                                    Theme::border()
                                })
                                .text_xs()
                                .text_color(if state.base_menu_open {
                                    Theme::text_primary()
                                } else {
                                    Theme::text_secondary()
                                })
                                .cursor_pointer()
                                .hover(|s| s.bg(Theme::surface_hover()).text_color(Theme::text_primary()))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.toggle_git_base_menu(cx);
                                    }),
                                )
                                .child(trigger_label),
                        )
                    },
                )
                .when(
                    state.graph.is_some() && base_candidates.is_empty(),
                    |el| {
                        el.when_some(vs_base.zip(base_branch), |el, ((ahead, behind), base)| {
                            el.child(summary_pill(format!("vs {base}: +{ahead} -{behind}")))
                        })
                    },
                )
                .when_some(vs_origin, |el, (ahead, behind)| {
                    el.child(summary_pill(format!("origin: ↑{ahead} ↓{behind}")))
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .flex_shrink_0()
                .child(mode_tab_button(
                    "git-toggle-graph",
                    "Commits",
                    !state.graph_collapsed,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_git_graph_collapsed(cx);
                    }),
                ))
                .child(mode_tab_button(
                    "git-toggle-files",
                    "Files",
                    !state.files_collapsed,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_git_files_collapsed(cx);
                    }),
                ))
                .child(div().w(px(1.0)).h(px(14.0)).bg(Theme::border()))
                .child(mode_tab_button(
                    "git-mode-branch",
                    "Branch vs Base",
                    is_branch_mode,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.switch_git_diff_mode_branch_vs_base(cx);
                    }),
                ))
                .child(mode_tab_button(
                    "git-mode-working",
                    "Working Tree",
                    is_working_mode,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.switch_git_diff_mode_working_tree(cx);
                    }),
                ))
                .child(
                    div()
                        .id("git-modal-refresh")
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded(px(4.0))
                        .text_xs()
                        .text_color(Theme::text_secondary())
                        .cursor_pointer()
                        .hover(|s| s.bg(Theme::surface_hover()).text_color(Theme::text_primary()))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.refresh_git_modal(cx);
                            }),
                        )
                        .child("↻"),
                )
                .child(
                    div()
                        .id("git-modal-close")
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded(px(4.0))
                        .text_xs()
                        .text_color(Theme::text_secondary())
                        .cursor_pointer()
                        .hover(|s| s.bg(Theme::surface_hover()).text_color(Theme::text_primary()))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_git_modal(window, cx);
                            }),
                        )
                        .child("×"),
                ),
        )
}

fn render_base_branch_menu(
    candidates: &[String],
    active_base: Option<&str>,
    cx: &mut Context<TrimdeckWindow>,
) -> impl IntoElement {
    div()
        .id("git-base-dropdown")
        .absolute()
        .top(px(42.0))
        .left(px(180.0))
        .w(px(240.0))
        .max_h(px(260.0))
        .overflow_y_scroll()
        .rounded(px(6.0))
        .bg(Theme::chrome_bg())
        .border_1()
        .border_color(Theme::border())
        .shadow_lg()
        .py(px(4.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .children(candidates.iter().enumerate().map(|(idx, branch)| {
            let branch_name = branch.clone();
            let is_active = active_base == Some(branch.as_str());
            div()
                .id(("git-base-option", idx))
                .flex()
                .items_center()
                .justify_between()
                .px(px(10.0))
                .py(px(5.0))
                .text_xs()
                .cursor_pointer()
                .when(is_active, |el| {
                    el.bg(Theme::surface_active())
                        .text_color(Theme::accent())
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!is_active, |el| {
                    el.text_color(Theme::text_secondary())
                        .hover(|s| s.bg(Theme::surface_hover()).text_color(Theme::text_primary()))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.select_git_base_branch(branch_name.clone(), cx);
                    }),
                )
                .child(div().truncate().child(branch.clone()))
                .when(is_active, |el| el.child("✓"))
        }))
}

fn summary_pill(text: String) -> impl IntoElement {
    div()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(4.0))
        .bg(Theme::chrome_bg())
        .border_1()
        .border_color(Theme::border())
        .text_xs()
        .text_color(Theme::text_muted())
        .child(text)
}

fn mode_tab_button(
    id: &'static str,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(4.0))
        .text_xs()
        .cursor_pointer()
        .when(active, |el| {
            el.bg(Theme::surface_active())
                .text_color(Theme::text_primary())
                .font_weight(FontWeight::MEDIUM)
        })
        .when(!active, |el| {
            el.text_color(Theme::text_secondary())
                .hover(|s| s.bg(Theme::surface_hover()))
        })
        .on_mouse_down(MouseButton::Left, on_click)
        .child(label)
}

fn collapse_button(
    id: &'static str,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(4.0))
        .rounded(px(3.0))
        .cursor_pointer()
        .hover(|s| s.bg(Theme::surface_hover()).text_color(Theme::text_primary()))
        .on_mouse_down(MouseButton::Left, on_click)
        .child("«")
}

fn render_graph_pane(
    state: &GitModalState,
    rail_width: f32,
    cx: &mut Context<TrimdeckWindow>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .w(px(330.0))
        .flex_shrink_0()
        .h_full()
        .border_r_1()
        .border_color(Theme::border())
        .bg(Theme::sidebar_bg())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(12.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(Theme::border())
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(Theme::text_muted())
                .child("Commits")
                .child(collapse_button(
                    "git-collapse-graph",
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_git_graph_collapsed(cx);
                    }),
                )),
        )
        .child(
            div()
                .id("git-graph-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .when(state.graph_loading, |el| {
                    el.child(pane_message("Loading commit graph…"))
                })
                .when(!state.graph_loading && state.graph_error.is_some(), |el| {
                    let msg = state.graph_error.clone().unwrap_or_default();
                    let is_not_repo = msg.to_ascii_lowercase().contains("not a git repository");
                    el.child(alert_banner(&msg)).when(is_not_repo, |el| {
                        el.child(pane_message(
                            "Switch to a workspace tab inside a Git repository and click ↻.",
                        ))
                    })
                })
                .when(!state.graph_loading && state.graph_error.is_none(), |el| {
                    let nodes = state
                        .graph
                        .as_ref()
                        .map(|g| g.nodes.as_slice())
                        .unwrap_or(&[]);
                    if nodes.is_empty() {
                        el.child(pane_message("No commits found yet (unborn repository)."))
                    } else {
                        let mut rows = Vec::with_capacity(nodes.len());
                        for (idx, node) in nodes.iter().enumerate() {
                            let selected = state.selected_commit_hash.as_deref()
                                == Some(node.commit.hash.as_str());
                            rows.push(render_graph_row(idx, node, rail_width, selected, cx));
                        }
                        el.children(rows)
                    }
                }),
        )
}

fn render_graph_row(
    idx: usize,
    node: &GitGraphNode,
    rail_width: f32,
    selected: bool,
    cx: &mut Context<TrimdeckWindow>,
) -> impl IntoElement + use<> {
    let hash = node.commit.hash.clone();
    let short_hash = node.commit.short_hash.clone();
    let subject = node.commit.subject.clone();
    let author = node.commit.author.clone();
    let age = node.commit.relative_date.clone();
    let refs = node.commit.refs.clone();
    let dot_color = lane_color(node.lane);

    div()
        .id(("git-commit-row", idx))
        .flex()
        .flex_row()
        .items_center()
        .h(px(GRAPH_ROW_HEIGHT))
        .px(px(8.0))
        .gap(px(6.0))
        .border_b_1()
        .border_color(Theme::border())
        .cursor_pointer()
        .when(selected, |el| el.bg(Theme::surface_active()))
        .when(!selected, |el| el.hover(|s| s.bg(Theme::surface_hover())))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.select_git_commit(hash.clone(), cx);
            }),
        )
        .child(
            div()
                .relative()
                .w(px(rail_width))
                .h_full()
                .flex_shrink_0()
                .overflow_hidden()
                .children(node.active_lanes.iter().copied().map(|lane| {
                    div()
                        .absolute()
                        .left(px(lane as f32 * LANE_WIDTH + 6.0))
                        .top_0()
                        .bottom_0()
                        .w(px(2.0))
                        .bg(lane_color(lane))
                }))
                .child(
                    div()
                        .absolute()
                        .left(px(node.lane as f32 * LANE_WIDTH + 3.0))
                        .top(px(GRAPH_ROW_HEIGHT * 0.5 - 4.0))
                        .w(px(8.0))
                        .h(px(8.0))
                        .rounded_full()
                        .bg(dot_color)
                        .border_1()
                        .border_color(Theme::sidebar_bg()),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .min_w_0()
                        .children(refs.into_iter().take(2).map(|r| {
                            div()
                                .px(px(4.0))
                                .rounded(px(3.0))
                                .bg(Theme::chrome_bg())
                                .border_1()
                                .border_color(dot_color)
                                .text_xs()
                                .text_color(dot_color)
                                .flex_shrink_0()
                                .child(r)
                        }))
                        .child(
                            div()
                                .text_xs()
                                .text_color(Theme::text_primary())
                                .truncate()
                                .child(subject),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_xs()
                        .text_color(Theme::text_muted())
                        .child(short_hash)
                        .child("·")
                        .child(div().truncate().child(author))
                        .child("·")
                        .child(age),
                ),
        )
}

fn split_file_path(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((dir, name)) => (dir, name),
        None => ("", path),
    }
}

fn file_status_badge(status: &str) -> (&'static str, Hsla) {
    match status {
        "added" => ("A", rgb(0x6bd49c).into()),
        "deleted" => ("D", rgb(0xf26d7d).into()),
        "renamed" => ("R", rgb(0x74a8f8).into()),
        "untracked" => ("?", rgb(0xeab05c).into()),
        _ => ("M", rgb(0x5cd6cc).into()),
    }
}

fn render_diff_pane(
    state: &GitModalState,
    mono_font: &str,
    cx: &mut Context<TrimdeckWindow>,
) -> impl IntoElement {
    let selected = state.selected_file();
    let mode_label = match &state.diff_mode {
        GitDiffMode::BranchVsBase => "Branch vs Base",
        GitDiffMode::WorkingTree => "Working Tree",
        GitDiffMode::Commit(_) => "Commit",
    };

    div()
        .flex()
        .flex_row()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .h_full()
        .bg(Theme::terminal_bg())
        .when(!state.files_collapsed, |el| {
            el.child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(230.0))
                    .flex_shrink_0()
                    .h_full()
                    .border_r_1()
                    .border_color(Theme::border())
                    .bg(Theme::chrome_bg())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(10.0))
                            .py(px(6.0))
                            .border_b_1()
                            .border_color(Theme::border())
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Theme::text_muted())
                            .child(if state.diffs.is_empty() {
                                mode_label.to_string()
                            } else {
                                format!("Changed Files ({})", state.diffs.len())
                            })
                            .child(collapse_button(
                                "git-collapse-files",
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_git_files_collapsed(cx);
                                }),
                            )),
                    )
                    .child(
                        div()
                            .id("git-file-list")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .when(state.diffs.is_empty() && !state.diff_loading, |el| {
                                el.child(
                                    div()
                                        .p(px(10.0))
                                        .text_xs()
                                        .text_color(Theme::text_muted())
                                        .child("No changed files."),
                                )
                            })
                            .children(state.diffs.iter().enumerate().map(|(idx, file)| {
                                render_changed_file_row(
                                    idx,
                                    file,
                                    idx == state.selected_file_idx,
                                    cx,
                                )
                            })),
                    ),
            )
        })
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .when_some(selected, |el, file| {
                    let (badge, badge_color) = file_status_badge(&file.status);
                    let header_path = match &file.old_path {
                        Some(old) => format!("{old} → {}", file.path),
                        None => file.path.clone(),
                    };
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .px(px(10.0))
                            .py(px(6.0))
                            .border_b_1()
                            .border_color(Theme::border())
                            .bg(Theme::chrome_bg())
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .px(px(4.0))
                                            .rounded(px(3.0))
                                            .border_1()
                                            .border_color(badge_color)
                                            .text_xs()
                                            .text_color(badge_color)
                                            .flex_shrink_0()
                                            .child(badge),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(Theme::text_primary())
                                            .truncate()
                                            .child(header_path),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(Theme::text_muted())
                                    .child(if file.is_binary {
                                        "binary".to_string()
                                    } else {
                                        format!("+{} -{}", file.additions, file.deletions)
                                    }),
                            ),
                    )
                })
                .child(
                    div()
                        .id("git-diff-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .when(state.diff_loading, |el| {
                            el.child(pane_message("Loading diff…"))
                        })
                        .when(!state.diff_loading && state.diff_error.is_some(), |el| {
                            let msg = state.diff_error.clone().unwrap_or_default();
                            el.child(alert_banner(&msg))
                        })
                        .when(!state.diff_loading && state.diff_error.is_none(), |el| {
                            match selected {
                                None if state.graph.is_none() && state.graph_error.is_some() => el
                                    .child(pane_message(
                                        "Open a tab inside a Git repository to inspect commits and diffs.",
                                    )),
                                None => el.child(pane_message("No changes to display.")),
                                Some(file) => el.child(render_file_diff(file, mono_font)),
                            }
                        }),
                ),
        )
}

fn render_changed_file_row(
    idx: usize,
    file: &FileDiff,
    is_active: bool,
    cx: &mut Context<TrimdeckWindow>,
) -> impl IntoElement + use<> {
    let (badge, badge_color) = file_status_badge(&file.status);
    let (dir, name) = split_file_path(&file.path);
    let dir_owned = dir.to_string();
    let name_owned = name.to_string();
    let stats = if file.is_binary {
        "bin".to_string()
    } else {
        format!("+{} -{}", file.additions, file.deletions)
    };

    div()
        .id(("git-file-row", idx))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .px(px(10.0))
        .py(px(6.0))
        .border_b_1()
        .border_color(Theme::border())
        .cursor_pointer()
        .when(is_active, |el| el.bg(Theme::surface_active()))
        .when(!is_active, |el| el.hover(|s| s.bg(Theme::surface_hover())))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.select_git_diff_file(idx, cx);
            }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .w(px(16.0))
                        .flex()
                        .justify_center()
                        .flex_shrink_0()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(badge_color)
                        .child(badge),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_xs()
                                .text_color(if is_active {
                                    Theme::text_primary()
                                } else {
                                    Theme::text_secondary()
                                })
                                .truncate()
                                .child(name_owned),
                        )
                        .when(!dir_owned.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(Theme::text_muted())
                                    .truncate()
                                    .child(dir_owned),
                            )
                        }),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(Theme::text_muted())
                .child(stats),
        )
}

fn render_file_diff(file: &FileDiff, mono_font: &str) -> impl IntoElement {
    let mono_font = mono_font.to_string();
    div()
        .flex()
        .flex_col()
        .w_full()
        .when(file.is_binary, |el| {
            el.child(alert_banner("Binary file — side-by-side preview unavailable."))
        })
        .when(file.truncated, |el| {
            el.child(alert_banner("Diff truncated to keep the editor responsive."))
        })
        .when(!file.is_binary, |el| {
            el.children(file.rows.iter().map(|row| render_diff_row(row, &mono_font)))
        })
}

fn render_diff_row(row: &SideBySideRow, mono_font: &str) -> impl IntoElement {
    if row.kind == DiffLineKind::HunkHeader {
        return div()
            .w_full()
            .px(px(10.0))
            .py(px(3.0))
            .bg(Theme::surface_active())
            .text_xs()
            .text_color(Theme::accent())
            .child(row.right_text.clone());
    }

    let (left_bg, right_bg) = match row.kind {
        DiffLineKind::Added => (Theme::terminal_bg(), rgba(0x2ea04328).into()),
        DiffLineKind::Deleted => (rgba(0xf8514928).into(), Theme::terminal_bg()),
        DiffLineKind::Changed => (rgba(0xf8514928).into(), rgba(0x2ea04328).into()),
        DiffLineKind::Equal | DiffLineKind::HunkHeader => {
            (Theme::terminal_bg(), Theme::terminal_bg())
        }
    };

    div()
        .flex()
        .flex_row()
        .w_full()
        .text_xs()
        .font_family(mono_font.to_string())
        .child(diff_cell(row.left_line_no, &row.left_text, left_bg))
        .child(
            div()
                .w(px(1.0))
                .flex_shrink_0()
                .bg(Theme::border()),
        )
        .child(diff_cell(row.right_line_no, &row.right_text, right_bg))
}

fn diff_cell(line_no: Option<usize>, text: &str, bg: Hsla) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .flex_1()
        .min_w_0()
        .bg(bg)
        .px(px(6.0))
        .py(px(1.0))
        .gap(px(8.0))
        .child(
            div()
                .w(px(32.0))
                .flex_shrink_0()
                .text_color(Theme::text_muted())
                .child(line_no.map(|n| n.to_string()).unwrap_or_default()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(Theme::text_primary())
                .truncate()
                .child(text.to_string()),
        )
}

fn alert_banner(text: &str) -> impl IntoElement {
    div()
        .w_full()
        .px(px(12.0))
        .py(px(6.0))
        .bg(Theme::chrome_bg())
        .border_b_1()
        .border_color(Theme::border())
        .text_xs()
        .text_color(Theme::alert())
        .child(text.to_string())
}

fn pane_message(text: &str) -> impl IntoElement {
    div()
        .p(px(16.0))
        .text_xs()
        .text_color(Theme::text_muted())
        .child(text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{GitCommit, GitGraphNode};

    fn sample_commit(hash: &str, subject: &str, refs: &[&str]) -> GitGraphNode {
        GitGraphNode {
            commit: GitCommit {
                hash: hash.to_string(),
                short_hash: hash.chars().take(7).collect(),
                parents: Vec::new(),
                author: "Alice".to_string(),
                relative_date: "1 hour ago".to_string(),
                subject: subject.to_string(),
                refs: refs.iter().map(|s| s.to_string()).collect(),
            },
            lane: 0,
            parent_lanes: Vec::new(),
            active_lanes: vec![0],
            is_merge_base: false,
        }
    }

    fn sample_snapshot(base: Option<&str>, commits: Vec<GitGraphNode>) -> GitGraphSnapshot {
        GitGraphSnapshot {
            current_branch: "feat/modal".to_string(),
            is_detached: false,
            base_branch: base.map(str::to_string),
            available_branches: vec!["main".to_string(), "feat/modal".to_string()],
            vs_base: Some((2, 1)),
            vs_origin: None,
            merge_base: Some("base000".to_string()),
            nodes: commits,
        }
    }

    fn sample_file_diff(path: &str) -> FileDiff {
        FileDiff {
            path: path.to_string(),
            old_path: None,
            status: "modified".to_string(),
            is_binary: false,
            truncated: false,
            additions: 1,
            deletions: 0,
            rows: Vec::new(),
        }
    }

    #[test]
    fn open_for_resets_state_and_advances_request_id() {
        let mut state = GitModalState::new();
        state.selected_file_idx = 3;
        state.diff_error = Some("old error".to_string());

        let req1 = state.open_for(Some(PathBuf::from("/repo")));
        assert!(state.open);
        assert!(state.graph_loading);
        assert_eq!(state.selected_file_idx, 0);
        assert_eq!(state.diff_error, None);
        assert_eq!(state.diff_mode, GitDiffMode::BranchVsBase);

        let req2 = state.open_for(Some(PathBuf::from("/other")));
        assert!(req2 > req1);
    }

    #[test]
    fn drops_stale_graph_and_diff_responses() {
        let mut state = GitModalState::new();
        let req1 = state.open_for(Some(PathBuf::from("/repo")));
        let req2 = state.begin_refresh();

        let applied_stale =
            state.apply_graph_result(req1, Ok(sample_snapshot(Some("main"), vec![])));
        assert!(!applied_stale);
        assert!(state.graph.is_none());
        assert!(state.graph_loading);

        let applied_fresh = state.apply_graph_result(
            req2,
            Ok(sample_snapshot(
                Some("main"),
                vec![sample_commit("aaa1111", "first", &["HEAD"])],
            )),
        );
        assert!(applied_fresh);
        assert!(!state.graph_loading);
        assert_eq!(state.graph.as_ref().unwrap().nodes.len(), 1);

        let (d1, _) = state.set_diff_mode_working_tree().unwrap();
        let (d2, _) = state.select_commit("aaa1111".to_string()).unwrap();

        assert!(!state.apply_diff_result(d1, Ok(vec![sample_file_diff("stale.rs")])));
        assert!(state.diffs.is_empty());

        assert!(state.apply_diff_result(d2, Ok(vec![sample_file_diff("fresh.rs")])));
        assert_eq!(
            state.selected_file().map(|f| f.path.as_str()),
            Some("fresh.rs")
        );
    }

    #[test]
    fn switching_modes_and_selecting_commits_updates_diff_source() {
        let mut state = GitModalState::new();
        let req = state.open_for(Some(PathBuf::from("/repo")));
        state.apply_graph_result(
            req,
            Ok(sample_snapshot(
                Some("main"),
                vec![
                    sample_commit("aaa1111", "top", &["HEAD"]),
                    sample_commit("bbb2222", "second", &[]),
                    sample_commit("ccc3333", "third", &["main"]),
                ],
            )),
        );

        assert_eq!(
            state.current_diff_source(),
            Some(GitDiffSource::BranchVsBase {
                base: "main".to_string()
            })
        );

        let (_, src) = state.set_diff_mode_working_tree().unwrap();
        assert_eq!(src, GitDiffSource::WorkingTree);
        assert!(state.selected_commit_hash.is_none());

        let (_, src) = state.select_commit("bbb2222".to_string()).unwrap();
        assert_eq!(
            src,
            GitDiffSource::Commit {
                hash: "bbb2222".to_string()
            }
        );

        let (_, src) = state.step_commit(1).unwrap();
        assert_eq!(
            src,
            GitDiffSource::Commit {
                hash: "ccc3333".to_string()
            }
        );

        // Clamps at end of commit list.
        let (_, src) = state.step_commit(5).unwrap();
        assert_eq!(
            src,
            GitDiffSource::Commit {
                hash: "ccc3333".to_string()
            }
        );

        let (_, src) = state.step_commit(-2).unwrap();
        assert_eq!(
            src,
            GitDiffSource::Commit {
                hash: "aaa1111".to_string()
            }
        );

        let (_, src) = state.set_diff_mode_branch_vs_base().unwrap();
        assert_eq!(
            src,
            GitDiffSource::BranchVsBase {
                base: "main".to_string()
            }
        );
        assert!(state.selected_commit_hash.is_none());
    }

    #[test]
    fn handles_non_git_error_and_close_invalidation() {
        let mut state = GitModalState::new();
        let req = state.open_for(Some(PathBuf::from("/not-a-repo")));
        assert!(state.apply_graph_result(req, Err("not a git repository".to_string())));
        assert_eq!(state.graph_error.as_deref(), Some("not a git repository"));
        assert!(state.graph.is_none());
        assert!(!state.graph_loading);
        assert_eq!(state.current_diff_source(), None);

        let in_flight = state.begin_refresh();
        state.close();
        assert!(!state.open);
        assert!(!state.apply_graph_result(in_flight, Ok(sample_snapshot(Some("main"), vec![]))));
    }

    #[test]
    fn active_copy_value_normalizes_detached_head() {
        let mut state = GitModalState::new();
        assert_eq!(state.active_copy_value(), None);

        let req = state.open_for(Some(PathBuf::from("/repo")));
        state.apply_graph_result(req, Ok(sample_snapshot(Some("main"), vec![])));
        assert_eq!(state.active_copy_value().as_deref(), Some("feat/modal"));

        let mut detached = sample_snapshot(None, vec![]);
        detached.current_branch = "@9f8e7d6".to_string();
        detached.is_detached = true;
        let req2 = state.begin_refresh();
        state.apply_graph_result(req2, Ok(detached));
        assert_eq!(state.active_copy_value().as_deref(), Some("9f8e7d6"));
    }

    #[test]
    fn select_file_and_diff_results_clamp_and_handle_errors() {
        let mut state = GitModalState::new();
        let _ = state.open_for(Some(PathBuf::from("/repo")));
        // Empty diffs always clamp to 0.
        state.select_file(4);
        assert_eq!(state.selected_file_idx, 0);
        assert!(state.selected_file().is_none());

        let (d1, _) = state.begin_diff(GitDiffSource::WorkingTree);
        assert!(state.apply_diff_result(
            d1,
            Ok(vec![
                sample_file_diff("a.rs"),
                sample_file_diff("b.rs"),
                sample_file_diff("c.rs"),
            ])
        ));
        state.select_file(99);
        assert_eq!(state.selected_file_idx, 2);
        assert_eq!(state.selected_file().map(|f| f.path.as_str()), Some("c.rs"));

        // Shorter diff result clamps selected_file_idx cleanly.
        let (d2, _) = state.begin_diff(GitDiffSource::WorkingTree);
        state.selected_file_idx = 2;
        assert!(state.apply_diff_result(d2, Ok(vec![sample_file_diff("only.rs")])));
        assert_eq!(state.selected_file_idx, 0);

        // Error clears diffs and records diff_error.
        let (d3, _) = state.begin_diff(GitDiffSource::WorkingTree);
        assert!(state.apply_diff_result(d3, Err("git diff failed".to_string())));
        assert!(state.diffs.is_empty());
        assert_eq!(state.selected_file_idx, 0);
        assert_eq!(state.diff_error.as_deref(), Some("git diff failed"));
    }

    #[test]
    fn step_commit_returns_none_when_graph_is_missing_or_empty() {
        let mut state = GitModalState::new();
        let req = state.open_for(Some(PathBuf::from("/repo")));
        assert_eq!(state.step_commit(1), None);

        state.apply_graph_result(req, Ok(sample_snapshot(Some("main"), vec![])));
        assert_eq!(state.step_commit(1), None);
        assert_eq!(state.step_commit(-1), None);
    }

    #[test]
    fn base_branch_candidates_deduplicate_and_exclude_current_head() {
        let mut state = GitModalState::new();
        assert!(state.base_branch_candidates().is_empty());

        let req = state.open_for(Some(PathBuf::from("/repo")));
        let mut snap = sample_snapshot(Some("main"), vec![]);
        snap.current_branch = "feat/modal".to_string();
        snap.available_branches = vec![
            "main".to_string(),
            "feat/modal".to_string(),
            "main".to_string(),
            "HEAD".to_string(),
            "origin".to_string(),
            "origin/HEAD".to_string(),
            "origin/main".to_string(),
            "origin/feat/modal".to_string(),
            "release/1.0".to_string(),
            "".to_string(),
        ];
        state.apply_graph_result(req, Ok(snap));

        assert_eq!(
            state.base_branch_candidates(),
            vec![
                "main".to_string(),
                "origin/main".to_string(),
                "origin/feat/modal".to_string(),
                "release/1.0".to_string(),
            ]
        );
    }

    #[test]
    fn base_branch_candidates_keep_all_branches_when_head_is_detached() {
        let mut state = GitModalState::new();
        let req = state.open_for(Some(PathBuf::from("/repo")));
        let mut snap = sample_snapshot(Some("main"), vec![]);
        snap.current_branch = "@9f8e7d6".to_string();
        snap.is_detached = true;
        snap.available_branches = vec![
            "main".to_string(),
            "origin/main".to_string(),
            "develop".to_string(),
        ];
        state.apply_graph_result(req, Ok(snap));

        assert_eq!(
            state.base_branch_candidates(),
            vec![
                "main".to_string(),
                "origin/main".to_string(),
                "develop".to_string(),
            ]
        );
    }

    #[test]
    fn set_preferred_base_resets_commit_and_triggers_reload() {
        let mut state = GitModalState::new();
        let req1 = state.open_for(Some(PathBuf::from("/repo")));
        state.apply_graph_result(
            req1,
            Ok(sample_snapshot(
                Some("main"),
                vec![sample_commit("aaa1111", "top", &["HEAD"])],
            )),
        );
        let (stale_diff, _) = state.select_commit("aaa1111".to_string()).unwrap();
        state.toggle_base_menu();
        assert!(state.base_menu_open);

        let req2 = state
            .set_preferred_base("origin/main".to_string())
            .expect("should return a reload request ID");
        assert!(req2 > req1);
        assert_eq!(state.preferred_base.as_deref(), Some("origin/main"));
        assert!(!state.base_menu_open);
        assert!(state.graph_loading);
        assert!(state.selected_commit_hash.is_none());
        assert_eq!(state.diff_mode, GitDiffMode::BranchVsBase);
        assert!(!state.apply_diff_result(stale_diff, Ok(vec![sample_file_diff("stale.rs")])));

        // Empty base is rejected cleanly.
        assert_eq!(state.set_preferred_base("   ".to_string()), None);

        // Switching to a different workspace clears the previous repo's preferred base.
        let _ = state.open_for(Some(PathBuf::from("/other-repo")));
        assert_eq!(state.preferred_base, None);
        assert!(!state.base_menu_open);
    }

    #[test]
    fn state_transitions_dismiss_open_base_menu() {
        let mut state = GitModalState::new();
        let req = state.open_for(Some(PathBuf::from("/repo")));
        state.apply_graph_result(
            req,
            Ok(sample_snapshot(
                Some("main"),
                vec![sample_commit("aaa1111", "top", &["HEAD"])],
            )),
        );

        state.toggle_base_menu();
        assert!(state.base_menu_open);
        let _ = state.begin_refresh();
        assert!(!state.base_menu_open);

        state.toggle_base_menu();
        assert!(state.base_menu_open);
        let _ = state.set_diff_mode_working_tree();
        assert!(!state.base_menu_open);

        state.toggle_base_menu();
        assert!(state.base_menu_open);
        let _ = state.set_diff_mode_branch_vs_base();
        assert!(!state.base_menu_open);

        state.toggle_base_menu();
        assert!(state.base_menu_open);
        let _ = state.select_commit("aaa1111".to_string());
        assert!(!state.base_menu_open);
    }

    #[test]
    fn split_file_path_and_status_badges_handle_nested_and_untracked_files() {
        assert_eq!(split_file_path("README.md"), ("", "README.md"));
        assert_eq!(
            split_file_path("src/ui/git_modal.rs"),
            ("src/ui", "git_modal.rs")
        );
        assert_eq!(file_status_badge("added").0, "A");
        assert_eq!(file_status_badge("modified").0, "M");
        assert_eq!(file_status_badge("deleted").0, "D");
        assert_eq!(file_status_badge("renamed").0, "R");
        assert_eq!(file_status_badge("untracked").0, "?");
    }

    #[test]
    fn column_collapse_toggles_persist_across_refresh_and_base_change() {
        let mut state = GitModalState::new();
        assert!(!state.graph_collapsed);
        assert!(!state.files_collapsed);

        let _ = state.open_for(Some(PathBuf::from("/repo")));
        state.toggle_base_menu();
        assert!(state.base_menu_open);
        state.toggle_graph_collapsed();
        assert!(!state.base_menu_open);
        state.toggle_base_menu();
        state.toggle_files_collapsed();
        assert!(!state.base_menu_open);
        assert!(state.graph_collapsed);
        assert!(state.files_collapsed);

        let _ = state.begin_refresh();
        let _ = state.set_preferred_base("main".to_string());
        assert!(state.graph_collapsed);
        assert!(state.files_collapsed);

        state.toggle_graph_collapsed();
        assert!(!state.graph_collapsed);
        assert!(state.files_collapsed);
    }
}
