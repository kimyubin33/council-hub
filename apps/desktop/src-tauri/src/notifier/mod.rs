//! Short-lived, non-activating overlay. Windows may throttle background
//! WebViews, so the queue, deadlines and pointer sampling live here.
use core_types::notifier::{Card, Frame, Item, Kind, Preferences, Snapshot};
use std::{
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{Manager, State, WebviewWindow};
use tokio::{
    sync::Notify,
    time::{sleep, timeout},
};
mod queue;

#[derive(Default)]
pub struct Desk {
    queue: Mutex<queue::Queue>,
    wake: Notify,
}
impl Desk {
    fn lock(&self) -> std::sync::MutexGuard<'_, queue::Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }
}
type Result<T> = std::result::Result<T, &'static str>;
fn only(w: &WebviewWindow, label: &str) -> Result<()> {
    if w.label() != label {
        Err("WRONG_WINDOW")
    } else {
        Ok(())
    }
}
fn minute() -> u16 {
    ((SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 60
        + 540)
        % 1440) as u16
}

#[tauri::command]
pub async fn notifier_sync(
    window: WebviewWindow,
    desk: State<'_, Desk>,
    data: Snapshot,
) -> Result<()> {
    only(&window, "main")?;
    let hidden = {
        let mut q = desk.lock();
        let old = q.active.is_some();
        q.sync(data);
        old && q.active.is_none()
    };
    if hidden && let Some(w) = window.get_webview_window("notifier") {
        let _ = w.hide();
    }
    desk.wake.notify_one();
    Ok(())
}

#[tauri::command]
pub async fn notifier_preview(
    window: WebviewWindow,
    desk: State<'_, Desk>,
    mascot: bool,
    reduced: bool,
    kind: Kind,
) -> Result<()> {
    only(&window, "main")?;
    if desktop_visibility::full_screen() {
        return Err("FULL_SCREEN");
    }
    if desk
        .lock()
        .preview(
            Preferences {
                mascot,
                reduced,
                ..Default::default()
            },
            kind,
        )
        .is_none()
    {
        return Err("SHOWING");
    }
    desk.wake.notify_one();
    Ok(())
}

#[tauri::command]
pub async fn notifier_wait(window: WebviewWindow, desk: State<'_, Desk>) -> Result<Frame> {
    only(&window, "notifier")?;
    loop {
        let ready = {
            let q = desk.lock();
            if let Some(active) = &q.active {
                return Ok(active.frame.clone());
            }
            q.ready()
        };
        if !ready {
            desk.wake.notified().await;
            continue;
        }
        // Coalesce notifications returned by different endpoints in one refresh.
        sleep(Duration::from_millis(180)).await;
        let blocked = desk.lock().blocked(minute()) || desktop_visibility::full_screen();
        if let Some(frame) = desk.lock().start(blocked) {
            return Ok(frame);
        }
        if blocked {
            let _ = timeout(Duration::from_millis(800), desk.wake.notified()).await;
        }
    }
}

const ENTER: Duration = Duration::from_millis(700);
const STAY: Duration = Duration::from_secs(6);
const EXIT: Duration = Duration::from_millis(320);

// Logical coordinates match the 300 x 116 card in notifier.css. The
// character, shadow and transparent rounded corners never capture clicks.
fn inside(x: f64, y: f64) -> bool {
    let dx = (x - 294.).abs() - 128.;
    let dy = (y - 92.).abs() - 36.;
    dx.max(0.).powi(2) + dy.max(0.).powi(2) <= 22. * 22.
}
fn placement(origin: (i32, i32), height: u32, scale: f64) -> tauri::PhysicalPosition<i32> {
    let y = (f64::from(height) * 0.6 - 92. * scale).round() as i32;
    tauri::PhysicalPosition::new(origin.0, origin.1 + y.max(0))
}
fn position(w: &WebviewWindow) -> Result<(tauri::PhysicalPosition<i32>, f64)> {
    let m = w.primary_monitor().ok().flatten().ok_or("NO_DISPLAY")?;
    let p = m.position();
    let pos = placement((p.x, p.y), m.size().height, m.scale_factor());
    w.set_position(pos).map_err(|_| "POSITION")?;
    w.set_size(tauri::LogicalSize::new(464., 184.))
        .map_err(|_| "SIZE")?;
    w.set_ignore_cursor_events(true).map_err(|_| "POINTER")?;
    w.show().map_err(|_| "DISPLAY")?;
    Ok((pos, m.scale_factor()))
}
#[derive(Default)]
struct Timer {
    elapsed: Duration,
    consumed: Duration,
}
impl Timer {
    fn step(&mut self, delta: Duration, hover: bool) -> bool {
        let prev = self.elapsed.saturating_sub(ENTER);
        self.elapsed += delta;
        if !hover {
            self.consumed += self.elapsed.saturating_sub(ENTER) - prev;
        }
        self.consumed >= STAY
    }
}
async fn present(w: &WebviewWindow, desk: &Desk, id: u64) -> Result<()> {
    let full = desktop_visibility::full_screen();
    {
        let mut q = desk.lock();
        let Some(d) = q.active.as_ref().filter(|d| d.frame.id == id) else {
            return Ok(());
        };
        if full || (!d.preview && q.blocked(minute())) {
            q.defer();
            return Ok(());
        }
    }
    let (origin, scale) = position(w)?;
    let mut hover = false;
    let mut timer = Timer::default();
    let mut prev = Instant::now();
    let mut check = prev;
    loop {
        sleep(Duration::from_millis(24)).await;
        let now = Instant::now();
        let full = if now.duration_since(check) >= Duration::from_millis(250) {
            check = now;
            desktop_visibility::full_screen()
        } else {
            false
        };
        {
            let mut q = desk.lock();
            let Some(d) = q.active.as_ref().filter(|d| d.frame.id == id) else {
                return Ok(());
            };
            if d.clicked.is_some() {
                break;
            }
            if full || (!d.preview && q.blocked(minute())) {
                q.defer();
                return Ok(());
            }
        }
        let over = timer.elapsed >= ENTER
            && w.cursor_position().is_ok_and(|p| {
                inside(
                    (p.x - origin.x as f64) / scale,
                    (p.y - origin.y as f64) / scale,
                )
            });
        if hover != over {
            w.set_ignore_cursor_events(!over).map_err(|_| "POINTER")?;
            hover = over;
        }
        if timer.step(now.duration_since(prev), over) {
            break;
        }
        prev = now;
    }
    w.set_ignore_cursor_events(true).map_err(|_| "POINTER")?;
    let _ = w.eval("window.dispatchEvent(new Event('notifier-exit'))");
    sleep(EXIT).await;
    Ok(())
}

#[tauri::command]
pub async fn notifier_display(window: WebviewWindow, desk: State<'_, Desk>, id: u64) -> Result<()> {
    only(&window, "notifier")?;
    let result = present(&window, &desk, id).await;
    let _ = window.hide();
    let open = desk.lock().finish(id);
    if open && let Some(main) = window.get_webview_window("main") {
        let _ = main.unminimize();
        let _ = main.show();
        let _ = main.set_focus();
        // Never interpolate a title, route or message into JavaScript.
        let _ = main.eval("window.dispatchEvent(new Event('notifier-open'))");
    }
    result
}
#[tauri::command]
pub fn notifier_click(
    window: WebviewWindow,
    desk: State<'_, Desk>,
    id: u64,
    open: bool,
) -> Result<()> {
    only(&window, "notifier")?;
    if let Some(d) = desk.lock().active.as_mut().filter(|d| d.frame.id == id) {
        d.clicked.get_or_insert(open);
    }
    Ok(())
}

#[tauri::command]
pub fn notifier_take(
    window: WebviewWindow,
    desk: State<'_, Desk>,
) -> Result<Option<(u64, String)>> {
    only(&window, "main")?;
    Ok(desk.lock().route.take())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mask_excludes_the_arm_shadow_and_glass_corners() {
        for (x, y, ok) in [
            (10., 92., false),
            (110., 92., false),
            (143., 76., false),
            (144., 34., false),
            (444., 150., false),
            (411., 61., true),
            (148., 92., true),
            (294., 92., true),
            (300., 151., false),
        ] {
            assert_eq!(inside(x, y), ok);
        }
        assert_eq!(
            placement((-1920, 15), 1080, 1.5),
            tauri::PhysicalPosition::new(-1920, 525)
        );
    }
    #[test]
    fn six_seconds_exclude_entry_and_hover_time() {
        let mut t = Timer::default();
        assert!(!t.step(ENTER, false));
        assert!(!t.step(Duration::from_secs(4), false));
        assert!(!t.step(Duration::from_secs(30), true));
        assert!(!t.step(Duration::from_millis(1999), false));
        assert!(t.step(Duration::from_millis(1), false));
    }
}
