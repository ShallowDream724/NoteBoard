//! Review every document and specialty editor before posting any application close.
use super::{Desktop, Window, Windows};
use crate::app::CloseTarget;
use cpui::Ui;
use std::time::{Duration, Instant};

const WAIT_DIALOG: &str = "update-waiting";

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) enum WindowUpdate {
    #[default]
    Idle,
    Waiting,
    Review,
    Reviewing,
    Approved,
    Specialty,
    Closing,
}

pub(super) struct UpdateReview {
    origin: Window,
    windows: Vec<Window>,
    step: Step,
}

enum Step {
    Documents(usize),
    Specialties { index: usize, started: bool },
    Closing(Instant),
}

enum Progress {
    Waiting,
    Finished,
}

impl Windows {
    pub(super) fn update_review_frame(&mut self, id: Window, ui: &mut Ui<'_>) {
        let Some(mut review) = self
            .update_review
            .take()
            .or_else(|| self.begin_update_review(ui))
        else {
            return;
        };
        let progress = self.step_update_review(id, ui, &mut review);
        match progress {
            Ok(Progress::Waiting) => self.update_review = Some(review),
            Ok(Progress::Finished) => {}
            Err(error) => {
                self.abort_update_review(&review);
                if !error.is_empty()
                    && let Some((_, desktop)) = self.desktop.get_mut(&review.origin)
                {
                    desktop.report(error, true);
                }
                ui.waker().wake();
            }
        }
    }

    fn begin_update_review(&mut self, ui: &mut Ui<'_>) -> Option<UpdateReview> {
        let origin = self.registry.borrow_mut().update_requested.take()?;
        let mut windows: Vec<_> = self
            .registry
            .borrow()
            .routes
            .iter()
            .filter_map(|(id, route)| (route.opened && !route.closed).then_some(*id))
            .collect();
        if !windows.contains(&origin)
            || self.routes_changing(&windows)
            || windows
                .iter()
                .any(|id| !self.desktop[id].1.available_for_update_review())
        {
            let desktop = &mut self.desktop.get_mut(&origin)?.1;
            desktop.preferences.cancel_update_close();
            desktop.report("有窗口或文件正在处理，请完成后重试更新。", false);
            return None;
        }
        windows.sort_by_cached_key(|id| (*id != origin, self.desktop[id].0.clone()));
        {
            let mut registry = self.registry.borrow_mut();
            for id in &windows {
                registry.routes.get_mut(id).expect("live window").update = WindowUpdate::Waiting;
            }
        }
        ui.waker().wake();
        Some(UpdateReview {
            origin,
            windows,
            step: Step::Specialties {
                index: 0,
                started: false,
            },
        })
    }

    fn routes_changing(&self, windows: &[Window]) -> bool {
        let registry = self.registry.borrow();
        !self.opening.is_empty()
            || windows
                .iter()
                .any(|id| registry.routes.get(id).is_none_or(|route| route.closed))
            || registry.routes.iter().any(|(id, route)| {
                !route.closed
                    && (!windows.contains(id)
                        || route.open.is_some()
                        || route.activate.is_some()
                        || !route.launches.is_empty())
            })
    }

    fn select_review_window(&self, id: Window, state: WindowUpdate, ui: &mut Ui<'_>) {
        self.registry
            .borrow_mut()
            .routes
            .get_mut(&id)
            .expect("reviewed window")
            .update = state;
        if id != ui.window() {
            ui.open_window(id, self.options.clone());
        }
        ui.waker().wake();
    }

    fn step_update_review(
        &mut self,
        id: Window,
        ui: &mut Ui<'_>,
        review: &mut UpdateReview,
    ) -> Result<Progress, String> {
        if !self.desktop[&review.origin]
            .1
            .preferences
            .update_restart_armed()
        {
            return Err(String::new());
        }
        if self.routes_changing(&review.windows) {
            return Err("有文件或窗口正在打开，请重试更新。".into());
        }

        match review.step {
            Step::Documents(index) => {
                let target = review.windows[index];
                let phase = self.registry.borrow().routes[&target].update;
                if phase == WindowUpdate::Review && id == target {
                    let desktop = &mut self.desktop.get_mut(&target).expect("reviewed window").1;
                    if !desktop.available_for_update_review() {
                        return Err("有文档正在保存或关闭，请完成后重试更新。".into());
                    }
                    desktop.preferences.dismiss_for_update(ui);
                    self.registry
                        .borrow_mut()
                        .routes
                        .get_mut(&target)
                        .expect("reviewed window")
                        .update = WindowUpdate::Reviewing;
                    desktop.request_close(CloseTarget::Window, ui);
                }
                if phase == WindowUpdate::Approved {
                    if let Some(&next) = review.windows.get(index + 1) {
                        self.select_review_window(next, WindowUpdate::Review, ui);
                        review.step = Step::Documents(index + 1);
                    } else {
                        self.commit_update_review(review, ui)?;
                    }
                }
            }
            Step::Specialties { index, started } => {
                #[cfg(windows)]
                {
                    use crate::specialty::UpdateClose;
                    let next = review
                        .windows
                        .iter()
                        .enumerate()
                        .skip(index)
                        .find(|(_, window)| self.desktop[window].1.specialties.any());
                    if let Some((index, &window)) = next {
                        if !started {
                            self.select_review_window(window, WindowUpdate::Specialty, ui);
                            let desktop =
                                &mut self.desktop.get_mut(&window).expect("reviewed window").1;
                            desktop.specialties.begin_update_close()?;
                            review.step = Step::Specialties {
                                index,
                                started: true,
                            };
                        }
                        if id == window {
                            let desktop =
                                &mut self.desktop.get_mut(&window).expect("reviewed window").1;
                            desktop.preferences.dismiss_for_update(ui);
                            let approval = desktop.specialties.poll_update_close();
                            desktop.apply_update_images(ui)?;
                            if let Some(tab) = desktop.specialties.update_close_tab()
                                && Some(tab) != desktop.active
                            {
                                desktop.activate(tab, ui);
                            }
                            match approval {
                                UpdateClose::Pending => {
                                    ui.request_repaint_after(Duration::from_millis(120))
                                }
                                UpdateClose::Cancelled => return Err(String::new()),
                                UpdateClose::Approved => {
                                    self.select_review_window(window, WindowUpdate::Approved, ui);
                                    review.step = Step::Specialties {
                                        index: index + 1,
                                        started: false,
                                    };
                                }
                            }
                        }
                        return Ok(Progress::Waiting);
                    }
                }
                #[cfg(not(windows))]
                let _ = (index, started);
                self.select_review_window(review.origin, WindowUpdate::Review, ui);
                review.step = Step::Documents(0);
            }
            Step::Closing(deadline) => {
                #[cfg(windows)]
                if review
                    .windows
                    .iter()
                    .any(|window| self.desktop[window].1.specialties.any())
                {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err("专用编辑器尚未退出，请完成后重试更新。".into());
                    }
                    ui.request_repaint_after(deadline.saturating_duration_since(now));
                    return Ok(Progress::Waiting);
                }
                #[cfg(not(windows))]
                let _ = deadline;
                self.ensure_approved_documents(review)?;
                let last = review.origin;
                for window in review
                    .windows
                    .iter()
                    .copied()
                    .filter(|window| *window != last)
                    .chain(std::iter::once(last))
                {
                    let desktop = &mut self.desktop.get_mut(&window).expect("reviewed window").1;
                    desktop.navigation.save_recent();
                    desktop.write_session();
                    self.registry
                        .borrow_mut()
                        .routes
                        .get_mut(&window)
                        .expect("reviewed window")
                        .closed = true;
                }
                self.desktop
                    .get_mut(&last)
                    .expect("update origin")
                    .1
                    .preferences
                    .finish_exit();
                let signal = self.desktop[&last].1.preferences.exit_signal();
                self.exit_signal.store(
                    signal.load(super::Ordering::Acquire),
                    super::Ordering::Release,
                );
                ui.waker().wake();
                return Ok(Progress::Finished);
            }
        }
        Ok(Progress::Waiting)
    }

    fn commit_update_review(
        &mut self,
        review: &mut UpdateReview,
        ui: &Ui<'_>,
    ) -> Result<(), String> {
        self.ensure_approved_documents(review)?;
        if !self
            .registry
            .borrow()
            .inbox
            .as_ref()
            .is_none_or(super::Inbox::close_when_idle)
        {
            return Err("有文件正在打开，请重试更新。".into());
        }
        review.step = Step::Closing(Instant::now() + Duration::from_secs(15));
        for window in &review.windows {
            self.registry
                .borrow_mut()
                .routes
                .get_mut(window)
                .expect("reviewed window")
                .update = WindowUpdate::Closing;
            #[cfg(windows)]
            {
                let specialties = &mut self
                    .desktop
                    .get_mut(window)
                    .expect("reviewed window")
                    .1
                    .specialties;
                if specialties.any() {
                    specialties.commit_update_close()?;
                }
            }
        }
        ui.waker().wake();
        Ok(())
    }

    fn ensure_approved_documents(&self, review: &UpdateReview) -> Result<(), String> {
        let routes = &self.registry.borrow().routes;
        for window in &review.windows {
            let desktop = &self.desktop[window].1;
            let dirty = desktop.dirty_documents(CloseTarget::Window);
            if !matches!(
                routes[window].update,
                WindowUpdate::Approved | WindowUpdate::Closing
            ) || !desktop.available_for_update_review()
                || dirty
                    .iter()
                    .any(|document| !desktop.window_review.contains(document))
            {
                return Err("有窗口的未保存内容已变化，请重新确认更新。".into());
            }
        }
        Ok(())
    }

    fn abort_update_review(&mut self, review: &UpdateReview) {
        if matches!(review.step, Step::Closing(_))
            && let Some(inbox) = &self.registry.borrow().inbox
        {
            inbox.resume();
        }
        for window in &review.windows {
            if let Some((_, desktop)) = self.desktop.get_mut(window) {
                #[cfg(windows)]
                desktop.specialties.abort_update_close();
                desktop.preferences.cancel_update_close();
                desktop.pending_close = None;
                desktop.closing_after_save = None;
                desktop.staging_close = None;
                desktop.window_review.clear();
                desktop.recovery.reset_retention();
            }
            if let Some(route) = self.registry.borrow_mut().routes.get_mut(window) {
                route.update = WindowUpdate::Idle;
            }
        }
    }
}

impl Desktop {
    pub(crate) fn begin_update_close(&mut self, ui: &Ui<'_>) {
        if let Some(window) = &self.window {
            window.registry.borrow_mut().update_requested = Some(window.id);
            ui.waker().wake();
        } else {
            self.request_close(CloseTarget::Window, ui);
        }
    }

    fn available_for_update_review(&self) -> bool {
        #[cfg(windows)]
        if self.specialties.closing_window {
            return false;
        }
        !self.quitting
            && !self.files.busy
            && self.saving.is_empty()
            && self.save_dialog.is_none()
            && self.pending_close.is_none()
            && self.closing_after_save.is_none()
            && self.staging_close.is_none()
            && self.linked_issues.is_empty()
    }

    pub(crate) fn approved_update_close(&self, ui: &Ui<'_>) -> bool {
        let Some(window) = &self.window else {
            return false;
        };
        let mut registry = window.registry.borrow_mut();
        let route = registry
            .routes
            .get_mut(&window.id)
            .expect("registered window");
        if route.update != WindowUpdate::Reviewing {
            return false;
        }
        route.update = WindowUpdate::Approved;
        ui.waker().wake();
        true
    }

    fn update_state(&self) -> WindowUpdate {
        self.window.as_ref().map_or(WindowUpdate::Idle, |window| {
            window.registry.borrow().routes[&window.id].update
        })
    }

    pub(crate) fn update_committing(&self) -> bool {
        self.update_state() == WindowUpdate::Closing
    }

    pub(crate) fn update_prevents_ordinary_close(&self) -> bool {
        !matches!(
            self.update_state(),
            WindowUpdate::Idle | WindowUpdate::Reviewing
        )
    }

    pub(crate) fn cancel_on_system_close(&mut self) -> bool {
        let phase = self.update_state();
        if phase == WindowUpdate::Idle {
            return false;
        }
        if phase != WindowUpdate::Closing {
            self.preferences.cancel_update_close();
        }
        true
    }

    pub(crate) fn update_wait_dialog(&mut self, ui: &mut Ui<'_>) -> bool {
        let phase = self.update_state();
        let waiting = matches!(
            phase,
            WindowUpdate::Waiting | WindowUpdate::Approved | WindowUpdate::Closing
        );
        if !waiting {
            if ui.is_dialog_open(WAIT_DIALOG) {
                ui.close_dialog(WAIT_DIALOG);
            }
            return false;
        }
        if !ui.is_dialog_open(WAIT_DIALOG) {
            ui.open_dialog(WAIT_DIALOG);
        }
        ui.dialog(WAIT_DIALOG).title("准备更新").children(|ui| {
            if phase == WindowUpdate::Closing {
                ui.text("正在关闭窗口并安装更新…");
            } else {
                ui.text("正在等待其他窗口处理未保存的内容。");
                if ui.button("取消更新").ghost().clicked() {
                    self.preferences.cancel_update_close();
                    ui.waker().wake();
                }
            }
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::windows::{Connection, Route};
    use crate::tab::TabId;
    use std::{path::Path, rc::Rc};

    fn dirty_window(path: &Path) -> (Desktop, TabId) {
        std::fs::write(path, "original").unwrap();
        let mut desktop = Desktop::new(Vec::new(), false);
        let id = desktop.register_file(path).unwrap();
        let (file, text) = noteboard_workspace::open_text(path).unwrap();
        let tab = desktop.tab_mut(id).unwrap();
        tab.finish_open(file, text);
        tab.ready_mut().unwrap().source.replace(0..0, "draft ");
        (desktop, id)
    }

    #[test]
    fn update_review_is_a_barrier_and_cancellation_keeps_existing_drafts() {
        let directory = tempfile::tempdir().unwrap();
        let first_path = directory.path().join("first.txt");
        let second_path = directory.path().join("second.txt");
        let (first, first_tab) = dirty_window(&first_path);
        let (mut second, second_tab) = dirty_window(&second_path);
        let main = Window::MAIN;
        let peer = Window::named("update-second");
        let mut app = Windows::new(first, cpui::Options::new("NoteBoard"), None);
        second.window = Some(Connection {
            id: peer,
            registry: Rc::clone(&app.registry),
        });
        app.desktop.insert(peer, ("Peer".into(), second));
        app.registry.borrow_mut().routes.insert(
            peer,
            Route {
                opened: true,
                ..Route::default()
            },
        );
        let review = UpdateReview {
            origin: main,
            windows: vec![main, peer],
            step: Step::Documents(1),
        };

        for window in [main, peer] {
            let desktop = &mut app.desktop.get_mut(&window).unwrap().1;
            desktop.window_review = desktop.dirty_documents(CloseTarget::Window);
        }
        app.registry
            .borrow_mut()
            .routes
            .get_mut(&main)
            .unwrap()
            .update = WindowUpdate::Approved;
        assert!(app.ensure_approved_documents(&review).is_err());
        app.registry
            .borrow_mut()
            .routes
            .get_mut(&peer)
            .unwrap()
            .update = WindowUpdate::Approved;
        assert!(app.ensure_approved_documents(&review).is_ok());
        let peer_desktop = &mut app.desktop.get_mut(&peer).unwrap().1;
        peer_desktop
            .tab_mut(second_tab)
            .unwrap()
            .ready_mut()
            .unwrap()
            .source
            .replace(0..0, "new ");
        assert!(app.ensure_approved_documents(&review).is_err());

        app.abort_update_review(&review);
        for (window, tab, path) in [
            (main, first_tab, first_path),
            (peer, second_tab, second_path),
        ] {
            let desktop = &app.desktop[&window].1;
            assert!(desktop.tab(tab).unwrap().dirty());
            assert!(desktop.window_review.is_empty());
            assert_eq!(std::fs::read_to_string(path).unwrap(), "original");
            let routes = &app.registry.borrow().routes;
            assert!(!routes[&window].closed && routes[&window].update == WindowUpdate::Idle);
        }
    }
}
