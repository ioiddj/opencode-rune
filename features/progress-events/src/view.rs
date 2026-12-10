//! The run cards at a mount: a compact strip (at most three cards, newest first) of title,
//! current task, percent bar, the last file operation, and the last log line.

use opencode_i18n::t;
use opencode_ui::palette::{Pal, kit};
use rune::{Direction, El, TextStyle, col, el, icon, row, text};
use rune_kit::Loader;
use rune_theme_opencode::icons as ic;

use super::{FileOp, Mount, Phase, ProgressHost, Run, Store, TaskStatus};

const TITLE: TextStyle = TextStyle::new(13.0, 530.0).lh(20.0).tracking(-0.04);
const BODY: TextStyle = TextStyle::new(13.0, 440.0).lh(20.0).tracking(-0.04);
const META: TextStyle = TextStyle::new(12.0, 440.0).lh(20.0);
const CODE: TextStyle = TextStyle::new(11.0, 440.0).lh(16.0).mono();

/// Cards shown per mount at most.
const MAX_CARDS: usize = 3;

/// The strip for `mount`, or an empty element while disabled or nothing runs there.
pub fn strip<H: ProgressHost>(host: &H, store: &Store, p: &Pal, mount: Mount) -> El {
    if !host.progress_enabled() {
        return el();
    }
    let session = host.progress_active_session();
    let runs = store.visible(mount, session.as_deref());
    if runs.is_empty() {
        return el();
    }
    col()
        .key(match mount {
            Mount::Chat => "progress-chat-strip",
            Mount::Timeline => "progress-timeline-strip",
            Mount::WindowBottom => "progress-window-strip",
        })
        .w_full()
        .gap(8.0)
        .children(runs.iter().take(MAX_CARDS).map(|r| card(p, mount, r)))
}

fn card(p: &Pal, mount: Mount, run: &Run) -> El {
    let dimmed = run.phase == Phase::Stalled || run.phase == Phase::Cancelled;
    let ink = if dimmed { p.muted } else { p.text };
    let glyph: El = match run.phase {
        Phase::Running => Loader::new().size(14.0).build(&kit(p)),
        Phase::Stalled => icon(&ic::INFO, 14.0).color(p.faint),
        Phase::Completed => icon(&ic::CHECK, 14.0).color(p.success),
        Phase::Failed => icon(&ic::CLOSE, 14.0).color(p.danger),
        Phase::Cancelled => icon(&ic::CIRCLE_BAN_SIGN, 14.0).color(p.faint),
    };
    let right = match run.phase {
        Phase::Running => run.percent.map(|v| format!("{v:.0}%")).unwrap_or_default(),
        Phase::Stalled => t!("rune.progress.status.stalled").to_owned(),
        Phase::Completed => t!("rune.progress.status.completed").to_owned(),
        Phase::Failed => t!("rune.progress.status.failed").to_owned(),
        Phase::Cancelled => t!("rune.progress.status.cancelled").to_owned(),
    };
    let mut out = col()
                .key(format!(
            "progress-{}-{}",
            match mount {
                Mount::Chat => "chat",
                Mount::Timeline => "timeline",
                Mount::WindowBottom => "window",
            },
            run.id
        ))
        .w_full()
        .gap(6.0)
        .px(12.0)
        .py(10.0)
        .radius(8.0)
        .fill(p.layer1)
        .box_shadow(Pal::ring_in(p.border_muted))
        .child(
            row()
                .key("head")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(el().size(14.0, 14.0).center().child(glyph))
                .child(text(run.title.clone()).font(TITLE).color(ink).grow(1.0).shrink().min_w(0.0).truncate().dir(Direction::Auto))
                .children((!right.is_empty()).then(|| text(right).font(META).color(p.faint).shrink())),
        );
    if let Some(task) = &run.task {
        let mut line = task.clone();
        if let Some(detail) = &run.detail {
            line.push_str(" · ");
            line.push_str(detail);
        }
        let color = match run.task_status {
            TaskStatus::Failed => p.danger,
            TaskStatus::Done => p.faint,
            TaskStatus::Running => p.muted,
        };
        out = out.child(text(line).key("task").font(BODY).color(color).w_full().truncate().dir(Direction::Auto));
    }
    // Additive fields (etaMs/nextTask/queue): each renders only when the emitter sent it,
    // so pre-extension emitters see byte-identical cards.
    if matches!(run.phase, Phase::Running | Phase::Stalled)
        && let Some(eta) = run.eta_ms
    {
        out = out.child(text(format!("ETA {}", eta_label(eta))).key("eta").font(META).color(p.faint).w_full().truncate().dir(Direction::Auto));
    }
    if let Some(next) = &run.next_task
        && !next.is_empty()
    {
        out = out.child(text(format!("Next: {next}")).key("next-task").font(BODY).color(p.muted).w_full().truncate().dir(Direction::Auto));
    }
    if !run.queue.is_empty() {
        let shown: Vec<&str> = run.queue.iter().take(3).map(String::as_str).collect();
        let more = run.queue.len() - shown.len();
        let mut line = format!("Queued ({}): {}", run.queue.len(), shown.join(", "));
        if more > 0 {
            line.push_str(&format!(", +{more} more"));
        }
        out = out.child(text(line).key("queue").font(META).color(p.faint).w_full().truncate().dir(Direction::Auto));
    }
    if let Some(pct) = run.percent.filter(|_| run.phase != Phase::Failed) {
        let fill = if run.phase == Phase::Completed { p.success } else { p.bg_accent };
        out = out.child(
            row()
                .key("bar")
                .w_full()
                .h(4.0)
                .radius(2.0)
                .fill(p.layer2)
                .clip_rounded(2.0)
                .child(el().h(4.0).grow(pct as f32).shrink().min_w(0.0).fill(fill))
                .child(el().h(4.0).grow((100.0 - pct) as f32).shrink().min_w(0.0)),
        );
    }
    if let Some(file) = run.files.back() {
        out = out.child(text(file_line(file)).key("file").font(CODE).color(p.muted).w_full().truncate().dir(Direction::Ltr));
    }
    if let Some((level, message)) = run.log.back()
        && !message.is_empty()
    {
        let color = match level.as_str() {
            "error" => p.danger,
            "warn" => p.muted,
            _ => p.faint,
        };
        out = out.child(text(message.clone()).key("log").font(CODE).color(color).w_full().truncate().dir(Direction::Auto));
    }
    if let Some(summary) = &run.summary
        && !summary.is_empty()
    {
        out = out.child(text(summary.clone()).key("summary").font(BODY).color(p.muted).w_full().truncate().dir(Direction::Auto));
    }
    out
}

/// `copy src → dst · 50%` for the card's file line.
fn file_line(file: &FileOp) -> String {
    let mut line = if file.op.is_empty() { file.src.clone() } else { format!("{} {}", file.op, file.src) };
    if let Some(dst) = &file.dst {
        line.push_str(" → ");
        line.push_str(dst);
    }
    if let Some(p) = file.percent {
        line.push_str(&format!(" · {p:.0}%"));
    }
    line
}

/// `45000` → `45s`, `125000` → `2m`, `3900000` → `1h 5m`; sub-second estimates read `soon`.
fn eta_label(ms: i64) -> String {
    let s = ms / 1000;
    if s < 1 {
        return "soon".into();
    }
    if s < 60 {
        return format!("{s}s");
    }
    let m = s / 60;
    if m < 60 {
        return format!("{m}m");
    }
    format!("{}h {}m", m / 60, m % 60)
}
