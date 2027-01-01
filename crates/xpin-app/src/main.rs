#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod analysis;
mod apple_setup;
mod capture;
mod charging;
mod chart;
mod controls;
use xpin_core::{data, files, model};
mod device_menus;
mod input;
mod live;
mod overlays;
mod performance;
mod scroll;
mod sidebar;
#[cfg(feature = "snapshot")]
mod snapshot;
mod theme;

use data::{Metric, Mode};
use gpui::{prelude::*, *};
use model::{Desk, Page, Source, State};
use std::{path::PathBuf, time::Duration};
use theme::{Art, Theme};

#[derive(Clone, Copy, Debug)]
enum Overlay {
    Switch,
    Appearance,
    Diagnostics,
    AppleSetup,
    AppleImage(usize),
    Manual,
    Wifi(usize),
    Apps(usize),
    Layer(usize),
    Graphics(Source),
    Metrics(Source),
    Smooth(Source),
    Reset(Source),
    Thermal(Source),
    Board,
    Meter(usize),
    Chart(Source, Point<Pixels>),
    Filter,
    Remove(usize),
}

#[derive(Clone, Copy, Debug)]
enum Act {
    View(Overlay),
    Dismiss,
    ChangeMode(Mode),
    Dark(Option<bool>),
    Page(Page),
    Select(Source),
    Board(bool),
    Include(usize),
    Scan,
    Connect(usize),
    Wireless(usize),
    Known,
    App(usize, usize),
    Layer(usize, usize),
    Run(usize),
    Stop(usize),
    Reset(Source),
    Toggle(Source, Metric),
    Defaults(Source),
    Dual(Source),
    Columns(usize),
    ChargeMetric(Source, bool),
    All(Source),
    Clear(Source),
    Cut(Source),
    Undo(Source),
    Zoom(Source),
    Nudge(Source, bool, i32),
    Import,
    Export(Source),
    Remove(usize),
    Filter(u8),
    Compare(usize),
    Metric(Metric),
    Common,
    Meter(usize),
    ToggleCharge,
    FinishCharge,
    ResetCharge,
    ClearQuery,
    Device(live::DeviceAct),
}

struct XPin {
    work: [Desk; 2],
    demo: bool,
    hardware: capture::Hardware,
    apple: apple_setup::AppleSetup,
    index: usize,
    dark: Option<bool>,
    system_dark: bool,
    overlay: Option<Overlay>,
    drag: Option<chart::Drag>,
    focus: FocusHandle,
    search: Entity<input::Search>,
    toast: Option<String>,
    toast_id: u64,
    importing: bool,
    exporting: bool,
    width: f32,
    height: f32,
    board_scroll: ScrollHandle,
    scrolls: scroll::Scrolls,
    thumb: Option<scroll::ThumbDrag>,
}

impl XPin {
    fn new(window: &mut Window, cx: &mut Context<Self>, args: Vec<String>) -> Self {
        let has = |flag: &str| args.iter().any(|s| s == flag);
        let index = usize::from(has("--charge"));
        let demo = has("--demo") || !cfg!(any(windows, target_os = "macos"));
        let make_desk = if demo { Desk::new } else { Desk::empty };
        let mut work = [make_desk(Mode::Perf), make_desk(Mode::Charge)];
        let d = &mut work[index];
        d.board = has("--multi") && index == 0;
        if has("--analysis") {
            d.page = Page::Analysis;
        }
        if has("--records") {
            d.page = Page::Records;
        }
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let search = cx.new(input::Search::new);
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        if demo && !has("--still") {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this
                        .update(cx, |app, cx| {
                            for desk in &mut app.work {
                                desk.advance();
                            }
                            if app.desk().live() > 0 {
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        let mut app = Self {
            work,
            demo,
            hardware: capture::Hardware::default(),
            apple: apple_setup::AppleSetup::default(),
            index,
            dark: if has("--dark") {
                Some(true)
            } else if has("--light") {
                Some(false)
            } else {
                None
            },
            system_dark: false,
            overlay: has("--diagnostics").then_some(Overlay::Diagnostics),
            drag: None,
            focus,
            search,
            toast: None,
            toast_id: 0,
            importing: false,
            exporting: false,
            width: 1240.,
            height: 850.,
            board_scroll: ScrollHandle::new(),
            scrolls: scroll::Scrolls::default(),
            thumb: None,
        };
        app.scrolls
            .columns
            .resize_with(app.work[0].devices.len(), ScrollHandle::new);
        if !demo {
            app.start_hardware(cx);
        }
        if let Some(path) = args
            .iter()
            .find(|s| s.to_ascii_lowercase().ends_with(".jsonl"))
        {
            app.import_paths(vec![path.into()], cx);
        }
        app
    }
    fn desk(&self) -> &Desk {
        &self.work[self.index]
    }
    fn desk_mut(&mut self) -> &mut Desk {
        &mut self.work[self.index]
    }
    fn theme(&self) -> Theme {
        Theme::new(self.desk().mode, self.dark.unwrap_or(self.system_dark))
    }
    fn has_source(&self, src: Source) -> bool {
        match src {
            Source::Comparison => true,
            Source::Device(i) => i < self.desk().devices.len(),
            Source::Record(i) => i < self.desk().records.len(),
        }
    }
    fn notice(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.toast = Some(text.into());
        self.toast_id += 1;
        let id = self.toast_id;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2800))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.toast_id == id {
                    app.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn clear_query(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |v, cx| v.clear(window, cx));
    }
    fn import_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.importing {
            return;
        }
        self.importing = true;
        self.notice("正在读取本地记录…", cx);
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn(async move {
                    paths
                        .into_iter()
                        .map(|path| files::load(&path))
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.importing = false;
                let mut added = Vec::new();
                let mut errors = Vec::new();
                for res in loaded {
                    match res {
                        Ok(session) => {
                            let n = usize::from(session.mode == Mode::Charge);
                            let d = &mut app.work[n];
                            d.add_record(session);
                            added.push((n, d.records.len() - 1));
                        }
                        Err(e) => errors.push(e.to_string()),
                    }
                }
                if let Some(&(n, id)) = added.first() {
                    app.overlay = None;
                    app.hardware.close_menu();
                    app.drag = None;
                    app.index = n;
                    let d = app.desk_mut();
                    d.record = id;
                    d.filter = 0;
                    let ids: Vec<_> = added
                        .iter()
                        .filter(|(mode, _)| *mode == n)
                        .map(|(_, i)| *i)
                        .take(5)
                        .collect();
                    d.page = if ids.len() > 1 {
                        Page::Analysis
                    } else {
                        Page::Records
                    };
                    d.compare.items = ids;
                    d.reset_comparison();
                }
                let msg = if let Some(err) = errors.first() {
                    format!(
                        "已载入 {} 份，{} 份未载入 · {err}",
                        added.len(),
                        errors.len()
                    )
                } else {
                    format!("已只读载入 {} 份记录 · 剪辑不会写回原文件", added.len())
                };
                app.notice(msg, cx);
            });
        })
        .detach();
    }
    fn save_file(&mut self, src: Source, cx: &mut Context<Self>) {
        if self.exporting || src == Source::Comparison || !self.has_source(src) {
            return;
        }
        let s = self.desk().get(src);
        if s.line.selected_rows().is_empty() {
            self.notice("暂无可导出的数据", cx);
            return;
        }
        let idx = self.index;
        let session = s.clone();
        let stamp = session.stamp;
        let count = session.line.rows.len();
        let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let picker = cx.prompt_for_new_path(&home, Some(&files::export_name(s)));
        self.exporting = true;
        cx.spawn(async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(Some(path))) => Some(
                    cx.background_spawn(async move { files::save(&session, path) })
                        .await,
                ),
                Ok(Err(err)) => Some(Err(err)),
                _ => None,
            };
            let _ = this.update(cx, |app, cx| {
                app.exporting = false;
                match result {
                    Some(Ok(path)) => {
                        let d = &mut app.work[idx];
                        if let Source::Record(i) = src
                            && let Some(r) = d.records.get_mut(i)
                            && r.stamp == stamp
                            && r.line.rows.len() == count
                            && r.line.selection.is_none()
                        {
                            r.exported = true;
                        }
                        app.notice(
                            format!(
                                "已导出 · {}",
                                path.file_name().unwrap_or_default().to_string_lossy()
                            ),
                            cx,
                        );
                    }
                    Some(Err(e)) => app.notice(format!("导出失败 · {e}"), cx),
                    None => cx.notify(),
                }
            });
        })
        .detach();
    }

    fn reveal_device(&self, ix: usize) {
        let count = self
            .desk()
            .devices
            .iter()
            .filter(|s| s.connected && s.visible)
            .count();
        let width = self.board_width(count);
        let available = self.width - 256.;
        let x = ix as f32 * width;
        let old = -f32::from(self.board_scroll.offset().x);
        let next = old.min(x).max(x + width - available).max(0.);
        self.board_scroll.set_offset(point(px(-next), px(0.)));
    }

    fn act(&mut self, action: Act, window: &mut Window, cx: &mut Context<Self>) {
        use Act::*;
        self.drag = None;
        self.thumb = None;
        self.focus.focus(window, cx);
        if !self.demo {
            match self.device_action(action, window, cx) {
                Ok(true) => {
                    cx.notify();
                    return;
                }
                Ok(false) => {}
                Err(e) => {
                    if self.overlay.is_some() {
                        self.hardware.menu_message = e.to_string();
                    } else {
                        self.notice(e.to_string(), cx);
                    }
                    cx.notify();
                    return;
                }
            }
        }
        let prior = self.overlay.take();
        match action {
            Device(_) => {}
            View(menu) => {
                if matches!(menu, Overlay::Apps(_)) {
                    self.clear_query(window, cx);
                }
                self.overlay = Some(menu);
            }
            Dismiss => {}
            ChangeMode(mode) => {
                self.index = usize::from(mode == Mode::Charge);
                self.clear_query(window, cx);
                self.toast = None;
            }
            Dark(v) => self.dark = v,
            Page(page) => {
                self.desk_mut().page = page;
                self.clear_query(window, cx);
            }
            Select(src) => {
                self.scrolls.metrics.set_offset(point(px(0.), px(0.)));
                let d = self.desk_mut();
                match src {
                    Source::Device(i) => {
                        d.page = model::Page::Devices;
                        d.device = i;
                        d.devices[i].visible = true;
                        let ix = d.devices[..i]
                            .iter()
                            .filter(|s| s.visible && s.connected)
                            .count();
                        if d.board {
                            self.reveal_device(ix);
                        }
                    }
                    Source::Record(i) => {
                        d.page = model::Page::Records;
                        d.record = i;
                    }
                    Source::Comparison => d.page = model::Page::Analysis,
                }
            }
            Board(value) => self.desk_mut().board = value,
            Include(i) => {
                let d = self.desk_mut();
                if !d.devices[i].visible
                    || d.devices
                        .iter()
                        .filter(|s| s.visible && s.connected)
                        .count()
                        > 2
                {
                    d.devices[i].visible = !d.devices[i].visible;
                    if i == d.device && !d.devices[i].visible {
                        d.device = d
                            .devices
                            .iter()
                            .position(|s| s.visible && s.connected)
                            .unwrap_or(0);
                    }
                }
                self.overlay = prior;
            }
            Scan => {
                self.desk_mut().known = true;
                self.overlay = Some(Overlay::Manual);
            }
            Connect(i) => {
                let d = self.desk_mut();
                d.devices[i].connected = true;
                d.devices[i].visible = true;
                d.page = model::Page::Devices;
                d.device = i;
                d.board = d.mode == Mode::Perf;
                if d.board {
                    let ix = d.devices[..i]
                        .iter()
                        .filter(|s| s.visible && s.connected)
                        .count();
                    self.reveal_device(ix);
                }
                self.notice("已加入模拟设备 · 未访问实际调试服务", cx);
            }
            Wireless(i) => {
                let device = &mut self.desk_mut().devices[i];
                device.wireless = !device.wireless;
                self.notice("演示通道已切换，未更改手机连接", cx);
            }
            Known => {
                let d = self.desk_mut();
                d.known = !d.known;
            }
            App(i, n) => {
                let d = &mut self.desk_mut().devices[i];
                if !d.state.active() {
                    d.reset();
                    d.choose_app(n);
                    self.notice("已选择演示应用，点击开始采集可查看曲线", cx);
                }
            }
            Layer(i, n) => self.desk_mut().devices[i].layer = n,
            Run(i) => self.desk_mut().devices[i].toggle_pause(),
            Stop(i) => {
                self.desk_mut().stop(i);
                self.notice("采集已停止，演示记录已加入本次会话", cx);
            }
            Reset(src) => {
                self.desk_mut().get_mut(src).reset();
                self.notice("演示采样已重置", cx);
            }
            Toggle(src, m) => {
                self.desk_mut().get_mut(src).toggle(m);
                self.overlay = prior;
            }
            Defaults(src) => self.desk_mut().get_mut(src).extra.clear(),
            Dual(src) => {
                let s = self.desk_mut().get_mut(src);
                s.line.toggle_dual();
                s.exported = false;
            }
            Columns(n) => {
                self.desk_mut().columns = n;
                self.scrolls.metrics.set_offset(point(px(0.), px(0.)));
            }
            ChargeMetric(src, level) => self.desk_mut().get_mut(src).level_chart = level,
            All(src) => self.desk_mut().set_zoom(src, None),
            Clear(src) => self.desk_mut().set_selection(src, None),
            Cut(src) => {
                let s = self.desk_mut().get_mut(src);
                if s.line.selection.is_some() {
                    s.line.cut();
                    s.exported = false;
                    self.notice("已删除选区，可以撤销", cx);
                }
            }
            Undo(src) => {
                let s = self.desk_mut().get_mut(src);
                if s.line.can_undo() {
                    s.line.undo();
                    s.exported = false;
                    self.notice("已撤销上一次剪辑", cx);
                }
            }
            Zoom(src) => {
                let d = self.desk_mut();
                let sel = if src == Source::Comparison {
                    d.compare.selection
                } else {
                    d.get(src).line.selection
                };
                if let Some((a, b)) = sel
                    && b - a >= 0.001
                {
                    d.set_zoom(src, sel);
                    d.set_selection(src, None);
                }
            }
            Nudge(src, right, by) => {
                let line = &mut self.desk_mut().get_mut(src).line;
                if let Some(span) = line.selection {
                    let r = line.range(span);
                    if !r.is_empty() {
                        let start = r.start;
                        let end = r.end - 1;
                        let index =
                            if right { end } else { start }.saturating_add_signed(by as isize);
                        let next = if right {
                            (start, index.clamp(start, line.rows.len() - 1))
                        } else {
                            (index.min(end), end)
                        };
                        line.set_selection(Some((line.rows[next.0].time, line.rows[next.1].time)));
                    }
                }
            }
            Export(src) => self.save_file(src, cx),
            Import => {
                self.clear_query(window, cx);
                let rx = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: Some("打开 XPin 的 JSONL 记录".into()),
                });
                cx.spawn(async move |this, cx| {
                    let selected = rx.await;
                    let _ = this.update(cx, |app, cx| match selected {
                        Ok(Ok(Some(paths))) => app.import_paths(paths, cx),
                        Ok(Err(e)) => app.notice(e.to_string(), cx),
                        _ => {}
                    });
                })
                .detach();
            }
            Remove(i) => {
                let d = self.desk_mut();
                d.records.remove(i);
                d.compare.items.retain(|&k| k != i);
                for k in &mut d.compare.items {
                    if *k > i {
                        *k -= 1;
                    }
                }
                d.record = i.min(d.records.len().saturating_sub(1));
                d.reset_comparison();
                self.notice("已从当前列表移除，磁盘文件不受影响", cx);
            }
            Filter(n) => self.desk_mut().filter = n,
            Compare(i) => {
                let d = self.desk_mut();
                let items = &mut d.compare.items;
                if items.contains(&i) {
                    items.retain(|&k| k != i);
                } else if items.len() < 5 {
                    items.push(i);
                } else {
                    self.notice("最多同时对比 5 份记录", cx);
                    return;
                }
                d.reset_comparison();
            }
            Metric(metric) => self.desk_mut().compare.metric = metric,
            Common => {
                let d = self.desk_mut();
                d.compare.common = !d.compare.common;
                d.reset_comparison();
            }
            Meter(i) => {
                let s = &mut self.desk_mut().devices[i];
                s.meter = !s.meter;
                s.level_chart = !s.meter;
            }
            ToggleCharge => {
                let d = self.desk_mut();
                let pause = d.live() > 0;
                for s in d.devices.iter_mut().filter(|s| s.connected) {
                    if (s.state == State::Running) == pause {
                        s.toggle_pause();
                    }
                }
            }
            FinishCharge => {
                let d = self.desk_mut();
                for i in 0..d.devices.len() {
                    d.stop(i);
                }
                self.notice("测试已结束，记录已加入本次会话", cx);
            }
            ResetCharge => {
                for s in &mut self.desk_mut().devices {
                    s.state = State::Ready;
                    s.reset();
                }
            }
            ClearQuery => {
                self.clear_query(window, cx);
                self.overlay = prior;
            }
        }
        cx.notify();
    }
}

impl Render for XPin {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.width = f32::from(window.viewport_size().width);
        self.height = f32::from(window.viewport_size().height);
        self.system_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let t = self.theme();
        let d = self.desk();
        let src = d.selected();
        let main = match d.page {
            Page::Analysis => self.analysis(cx),
            Page::Records if d.records.is_empty() => self.empty_records(cx),
            Page::Devices
                if !self.has_source(src)
                    || (!self.demo
                        && d.connected() == 0
                        && !d.devices.iter().any(|s| s.state.active() || s.pending())) =>
            {
                self.empty_devices(cx)
            }
            Page::Devices if d.mode == Mode::Perf && d.board && d.connected() >= 2 => {
                self.board(cx)
            }
            _ if d.mode == Mode::Charge => self.charging(src, cx),
            _ => self.performance(src, cx),
        };
        let shell = div()
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .overflow_hidden()
            .bg(t.bg)
            .text_color(t.text)
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, win, cx| {
                let key = e.keystroke.key.as_str();
                let ctrl = e.keystroke.modifiers.control || e.keystroke.modifiers.platform;
                let src = app.desk().selected();
                if key == "escape" {
                    let cmd = if app.overlay.is_some() {
                        Act::Dismiss
                    } else if app.has_source(src) {
                        Act::Clear(src)
                    } else {
                        return;
                    };
                    app.act(cmd, win, cx);
                } else if ctrl && key == "w" {
                    win.remove_window();
                } else if app.overlay.is_none() && ctrl {
                    if key == "o" {
                        app.act(Act::Import, win, cx);
                    } else if src != Source::Comparison && app.has_source(src) {
                        if key == "z" {
                            app.act(Act::Undo(src), win, cx);
                        }
                        if key == "e" {
                            app.act(Act::Export(src), win, cx);
                        }
                    }
                }
            }))
            .on_mouse_move(cx.listener(|app, e: &MouseMoveEvent, _, cx| {
                if let Some(grip) = &app.thumb {
                    if e.pressed_button == Some(MouseButton::Left) {
                        grip.move_to(e.position.y);
                        cx.notify();
                    } else {
                        app.thumb = None;
                    }
                } else if app.drag.is_some() {
                    app.drag_to(e.position, e.pressed_button != Some(MouseButton::Left), cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, e: &MouseUpEvent, _, cx| {
                    app.thumb = None;
                    app.drag_to(e.position, true, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|app, _, _, _| {
                    app.drag = None;
                    app.thumb = None;
                }),
            )
            .child(self.sidebar(cx))
            .child(main);
        let shell = shell.when_some(self.overlay, |root, m| root.child(self.popup(m, cx)));
        shell.when_some(
            self.toast.clone().filter(|_| self.overlay.is_none()),
            |root, s| {
                root.child(
                    theme::row()
                        .absolute()
                        .left(px(0.))
                        .right(px(0.))
                        .top(px(12.))
                        .justify_center()
                        .child(
                            theme::row()
                                .py(px(9.))
                                .px(px(18.))
                                .max_w(px(self.width - 40.))
                                .bg(t.panel)
                                .rounded_full()
                                .shadow_md()
                                .border_1()
                                .border_color(t.line)
                                .gap(px(8.))
                                .child(theme::icon("info", 16., t.accent))
                                .child(theme::strong(s, 13., t.text).truncate()),
                        ),
                )
            },
        )
    }
}

fn main() {
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    #[cfg(feature = "snapshot")]
    if let Some(index) = args.iter().position(|a| a == "--snapshots") {
        let folder = args
            .get(index + 1)
            .expect("supply a new output directory after --snapshots");
        snapshot::run(folder.into());
        return;
    }
    gpui_platform::application()
        .with_assets(Art)
        .run(move |cx: &mut App| {
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let available = cx
                .primary_display()
                .map(|d| d.visible_bounds().size)
                .unwrap_or(size(px(1440.), px(960.)));
            let width = (f32::from(available.width) - 60.).clamp(980., 1340.);
            let height = (f32::from(available.height) - 82.).clamp(620., 912.);
            let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(960.), px(600.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(
                        if args.iter().any(|s| s == "--demo")
                            || !cfg!(any(windows, target_os = "macos"))
                        {
                            concat!("XPin  ·  演示模式  ", env!("CARGO_PKG_VERSION"))
                        } else {
                            concat!("XPin  ·  ", env!("CARGO_PKG_VERSION"), "  dev")
                        }
                        .into(),
                    ),
                    ..Default::default()
                }),
                ..Default::default()
            };
            cx.open_window(options, move |win, cx| {
                cx.activate(true);
                cx.new(|cx| XPin::new(win, cx, args))
            })
            .detach_and_log_err(cx);
        });
}
