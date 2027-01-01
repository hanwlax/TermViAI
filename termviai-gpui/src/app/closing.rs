//! A user close is scoped to the exact sessions shown in the dialog. Window
//! teardown and explicit detach never go through this path.
use super::*;
use anyhow::{Result, ensure};
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Pane(usize),
    Tab(usize),
    // The group number stays stable when groups are reordered or removed.
    Group(usize),
}

#[derive(Clone)]
pub struct ClosePlan {
    pub(super) scope: Scope,
    sessions: Vec<(usize, Arc<Session>)>,
}

impl Scope {
    fn panes(self, app: &AppView) -> Option<Vec<usize>> {
        match self {
            Self::Pane(id) => app.panes.contains_key(&id).then_some(vec![id]),
            Self::Tab(id) => Some(app.tabs.iter().find(|t| t.id == id)?.layout.panes()),
            Self::Group(number) => {
                let group = app.tab_groups.iter().position(|g| g.number == number)?;
                Some(
                    app.tabs
                        .iter()
                        .filter(|t| t.group == group)
                        .flat_map(|t| t.layout.panes())
                        .collect(),
                )
            }
        }
    }
}

impl ClosePlan {
    fn capture(scope: Scope, app: &AppView) -> Option<Self> {
        let sessions = scope
            .panes(app)?
            .into_iter()
            .map(|id| Some((id, app.panes.get(&id)?.session.clone())))
            .collect::<Option<_>>()?;
        Some(Self { scope, sessions })
    }

    fn current(&self, app: &AppView) -> bool {
        let Some(ids) = self.scope.panes(app) else {
            return false;
        };
        ids.len() == self.sessions.len()
            && self.sessions.iter().all(|(id, session)| {
                ids.contains(id)
                    && app
                        .panes
                        .get(id)
                        .is_some_and(|p| Arc::ptr_eq(session, &p.session))
            })
    }

    // A disconnected session can still have a live remote shell.
    fn live(&self) -> impl Iterator<Item = &Session> {
        self.sessions
            .iter()
            .map(|(_, s)| s.as_ref())
            .filter(|s| !s.remote.expired.load(Ordering::Acquire) && s.remote.ticket().is_some())
    }

    pub(super) fn prompt(&self) -> (&'static str, String, &'static str) {
        let title = match self.scope {
            Scope::Pane(_) => "Close terminal",
            Scope::Tab(_) => "Close tab",
            Scope::Group(_) => "Close tab group",
        };
        let count = self.live().count();
        if count == 0 {
            return (
                title,
                "Close the selected terminals? Running work may be interrupted.".into(),
                "Close",
            );
        }
        let other = if count < self.sessions.len() {
            " Other terminals will close either way."
        } else {
            ""
        };
        if self.live().any(|s| !s.online()) {
            return (
                title,
                format!(
                    "A persistent session is offline or connecting. Reconnect before ending it.{other}"
                ),
                "",
            );
        }
        let (noun, button) = if count == 1 {
            ("session", "End session")
        } else {
            ("sessions", "End sessions")
        };
        (
            title,
            format!(
                "End {count} persistent {noun}? This cannot be undone. Keep sessions to reconnect later.{other}"
            ),
            button,
        )
    }

    pub(super) fn has_live(&self) -> bool {
        self.live().next().is_some()
    }

    fn remove(self, app: &mut AppView, w: &mut Window, cx: &mut Context<AppView>) {
        match self.scope {
            Scope::Pane(id) => app.close_pane(id, w, cx),
            Scope::Tab(id) => app.close_tab(id, w, cx),
            Scope::Group(number) => {
                if let Some(i) = app.tab_groups.iter().position(|g| g.number == number) {
                    app.close_tab_group(i, w, cx);
                }
            }
        }
        // New Tab keeps the previous terminal's focus ID while its search field
        // has keyboard focus. A background close must not leave a dangling ID.
        app.focused = app.focused.filter(|id| app.panes.contains_key(id));
    }
}

impl AppView {
    pub(super) fn request_close(&mut self, scope: Scope, w: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = ClosePlan::capture(scope, self) else {
            return;
        };
        if self.closing.iter().any(|(pending, _)| {
            pending
                .sessions
                .iter()
                .any(|(id, _)| plan.sessions.iter().any(|(p, _)| p == id))
        }) {
            self.show_toast("Waiting for remote session to end", cx);
            return;
        }
        if (self.settings.confirm_close() && !plan.sessions.is_empty())
            || plan.live().any(|s| !s.online())
        {
            self.confirm = Some(Confirm::Close(plan));
            cx.notify();
        } else {
            let result = self.apply_close(plan, false, w, cx);
            self.notify_error(result, cx);
        }
    }

    pub(super) fn keep_sessions(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(Confirm::Close(plan)) = self.confirm.take() {
            let result = self.apply_close(plan, true, w, cx);
            self.notify_error(result, cx);
        }
    }

    pub(super) fn apply_close(
        &mut self,
        plan: ClosePlan,
        keep: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            plan.current(self),
            "The selected terminals changed. Please try again."
        );
        ensure!(
            keep || plan.live().all(|s| s.online()),
            "Reconnect before ending offline sessions."
        );
        // Serialize cancellation with publication of a new CREATE ticket.
        for (_, s) in &plan.sessions {
            if s.remote.ticket().is_none() {
                ensure!(
                    s.remote.prevent_creation(),
                    "Terminal connected while closing. Please try again."
                );
            }
        }
        if keep || !plan.has_live() {
            plan.remove(self, w, cx);
            return Ok(());
        }
        for s in plan.live() {
            s.terminate_remote()?;
        }
        // Dropping the panes here would cancel the transport before the writer
        // consumes Terminate. Keep them alive until KT or a terminal exit.
        self.show_close_progress = true;
        self.closing.push((plan, Instant::now()));
        cx.notify();
        Ok(())
    }

    pub(super) fn poll_closing(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        for i in (0..self.closing.len()).rev() {
            let (plan, since) = &self.closing[i];
            let done = !plan.has_live();
            if !done && since.elapsed() < Duration::from_secs(8) && plan.live().all(|s| s.online())
            {
                continue;
            }
            let (plan, _) = self.closing.swap_remove(i);
            if done && plan.current(self) {
                plan.remove(self, w, cx);
            } else {
                self.fail("Could not confirm closure of all selected terminals. Check their status before retrying.");
                cx.notify();
            }
        }
    }
}
