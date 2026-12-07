//! When the lit model's flyout opens beside its row, as in Desktop's model dialog
//! (`select-dialog.tsx:723-1068`): [`machine`] is Desktop's `select-dialog-machine.ts`, and this
//! module feeds it the pointer, the wheel, the keys and its timers. Every model has a flyout: its
//! efforts, or Default alone.
//!
//! - The first flyout waits 100 ms of the pointer on a row; while one is open, and for 300 ms
//!   after the pointer leaves it, the next opens at once.
//! - A safe triangle, from the pointer's last point on the flyout's row to the flyout's near
//!   corners, keeps the flyout while the pointer crosses other rows on its way in. Resting on a
//!   row inside it for 300 ms hands over to that row, as on macOS.
//! - A wheel scroll lights the row it brings under the pointer and moves the flyout beside it.
//! - The keys drive it too: the flyout opens beside the row the dialog opens on, and follows the
//!   highlight as the arrow keys and typing move it; rows they scroll under a still pointer leave
//!   the highlight where the keys put it.
//! - A new query starts the list from the top; results that land later for the same query bring
//!   the lit row back into view unless it's the first (`search-list.tsx:189-207`).

pub mod machine;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rune::machine::Attempt;
use rune::{El, PointerEvent, Tx};

use super::{Kind, PickerHost};
use machine::{Effect, Event, Onto, Point, Rect, State, Timer};

/// The machine's one timer (Desktop's `timer`): `Schedule` replaces it and `Cancel` clears it.
/// It's due at `at` on the window's clock (`Tx::clock`), and the poll fires it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Wait {
    #[default]
    Idle,
    Due { kind: Timer, attempt: Attempt, at: f64 },
}

/// The pointer (Desktop's `pointer`): `Moved` in this frame's input, else `Still`. A row coming
/// under a still pointer is the list scrolling (Desktop's `scroll` listener and `follow`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Pointer {
    #[default]
    Unknown,
    Moved(Point),
    Still(Point),
}

impl Pointer {
    fn point(self) -> Option<Point> {
        match self {
            Pointer::Unknown => None,
            Pointer::Moved(p) | Pointer::Still(p) => Some(p),
        }
    }
}

/// A flyout event queued by a pointer handler, with the `Tx::clock` it happened at.
#[derive(Clone, Debug)]
enum Pending {
    RowMoved { id: String, active: Option<String>, point: Point, flyout: Option<Rect>, clock: f64 },
    RowLeft { onto: Onto, point: Point, flyout: Option<Rect>, clock: f64 },
    PointerOutside { point: Point, flyout: Option<Rect>, clock: f64 },
    Scrolled { key: String, point: Point, clock: f64 },
    FlyoutEntered { clock: f64 },
}

#[derive(Clone, Debug, Default)]
pub struct Hover {
    state: State,
    wait: Cell<Wait>,
    /// Kept in a `Cell` so a pointer crossing updates it through `&self`, never bumping the
    /// enclosing `Tracked<PickersState>` (which would rebuild the whole view per crossing).
    pointer: Cell<Pointer>,
    /// The pointer's last point on a row: a row's move at the same point is rows moving under a
    /// still pointer, which Desktop's row skips (`movementX === 0 && movementY === 0`).
    row_at: Cell<Option<Point>>,
    /// Flyout events from pointer handlers, with the input clock they happened at, drained in
    /// [`poll`] so the 100/300 ms delays are measured from the input, not the poll.
    pending: RefCell<Vec<Pending>>,
    /// The arrow keys have moved through the results since the query last changed.
    pub navigated: bool,
    /// The query and the rows the list last revealed its highlight for.
    revealed: RefCell<Option<(String, u64)>>,
    /// Where the list and the flyout draw, in window points ([`El::on_drawn_layout_tx`]): the
    /// flyout flips beside its row where it doesn't fit, which layout doesn't know.
    list: Cell<Option<Rect>>,
    flyout: Cell<Option<Rect>>,
    /// The flyout's option under the pointer, by the model whose flyout it is.
    lit: Option<(String, String)>,
    /// Where the model list scrolled to and where its group headers sit, for the pinned
    /// header overlay. Shared through `Rc` so the scroller's offset callback (which gets no
    /// host) can write the offset the poll reads.
    pub list_scroll: ListScroll,
    /// The scroll offset at the last poll, to tell a moving fade from a still one.
    list_prev_offset: Cell<f32>,
    /// Which header the overlay pins: the last one scrolled past, if any.
    pub(crate) list_group: Cell<Option<usize>>,
}

/// One header row's span: its top in content points, its height, its heading, and the item
/// index of its workspace lead row, if it is one.
pub(crate) type HeaderSpan = (f32, f32, String, Option<usize>);

/// The model list's scroll offset and header positions (`top`, height, heading per header).
#[derive(Clone, Debug, Default)]
pub struct ListScroll {
    pub offset: Rc<Cell<f32>>,
    pub headers: Rc<RefCell<Vec<HeaderSpan>>>,
}

/// The pinned header at `offset`: the last header whose top scrolled above it.
fn group_at(headers: &[HeaderSpan], offset: f32) -> Option<usize> {
    headers.iter().rposition(|(top, _, _, _)| offset > *top)
}

impl Hover {
    pub(super) fn option(&self) -> Option<usize> {
        match self.state { State::Keyed { option, .. } => option, _ => None }
    }
    /// As the list opens: the highlight is the keys' until the pointer moves.
    pub fn fresh() -> Hover {
        Hover::default()
    }

    /// The model whose flyout shows (`selectFlyoutOpenId`).
    pub fn flyout_model(&self) -> Option<&str> {
        machine::flyout_id(&self.state)
    }

    /// The flyout's option under the pointer.
    pub fn lit(&self) -> Option<&str> {
        self.lit.as_ref().filter(|(model, _)| self.flyout_model() == Some(model)).map(|(_, option)| option.as_str())
    }

    fn timer_due(&self, now: f64, tx: &mut Tx) -> Option<(Timer, Attempt)> {
        let Wait::Due { kind, attempt, at } = self.wait.get() else { return None };
        if now + 1e-6 < at {
            tx.wake_at(at);
            return None;
        }
        self.wait.set(Wait::Idle);
        Some((kind, attempt))
    }
}

/// Whether `p` is inside the triangle from `apex` to the flyout's corners nearest it.
pub fn in_triangle(apex: Point, flyout: Rect, p: Point) -> bool {
    machine::inside(p, apex, Some(flyout))
}

/// What the pointer at `at` is over, as Desktop's `relatedTarget` and `event.target` say: the
/// flyout, a model row (`[data-slot="search-list-row"]`) rather than a header or the list's
/// padding, or anything else. `then` hears it after the handler.
fn onto<S: PickerHost>(s: &S, at: Point, tx: &mut Tx, then: impl FnOnce(&mut S, Onto, &mut Tx) + 'static) {
    if s.pickers().hover.flyout.get().is_some_and(|f| at[0] >= f[0] && at[0] <= f[0] + f[2] && at[1] >= f[1] && at[1] <= f[1] + f[3]) {
        return tx.element_at_in("effort-flyout", at[0], at[1], move |s: &mut S, _, tx: &mut Tx| then(s, Onto::Flyout, tx));
    }
    tx.element_at_in("picker-scroll", at[0], at[1], move |s: &mut S, picked, tx: &mut Tx| {
        let row = picked.is_some_and(|p| p.path().split('/').any(|seg| seg.starts_with("option-")));
        then(s, if row { Onto::Row } else { Onto::Outside }, tx)
    });
}

/// The model list's pointer, wheel and keys, for any [`PickerHost`].
pub trait ModelHover: PickerHost + Sized + 'static {
    /// Runs `event` through the flyout's machine and its effects (`runFlyoutEffect`).
    fn flyout_event(&mut self, event: Event<'_>, tx: &mut Tx) {
        let _ = self.flyout_event_at(event, None, tx);
    }

    /// [`flyout_event`](Self::flyout_event) with the clock the event happened at: a queued pointer
    /// event schedules its timer from the input, so deferring it a frame changes no delay.
    /// Returns whether anything changed: a no-op event (the pointer moving within one row)
    /// neither writes the tracked state nor reports a rebuild.
    fn flyout_event_at(&mut self, event: Event<'_>, clock: Option<f64>, tx: &mut Tx) -> bool {
        let before = self.pickers().hover.flyout_model().map(str::to_owned);
        let mut next = self.pickers().hover.state.clone();
        let effects: Vec<Effect> = machine::step(&mut next, event).into_iter().collect();
        let state_changed = next != self.pickers().hover.state;
        if !state_changed && effects.is_empty() {
            return false;
        }
        self.pickers_mut().hover.state = next;
        for effect in effects {
            match effect {
                Effect::Activate(id) => {
                    tx.instant();
                    crate::popover::jump_highlight();
                    self.pickers_mut().point(id);
                }
                Effect::Schedule { kind, attempt, delay } => {
                    let at = clock.unwrap_or_else(|| tx.clock()) + delay;
                    self.pickers().hover.wait.set(Wait::Due { kind, attempt, at });
                    tx.wake_at(at);
                }
                Effect::Cancel => self.pickers().hover.wait.set(Wait::Idle),
            }
        }
        if self.pickers().hover.flyout_model() != before.as_deref() {
            tx.instant();
        }
        true
    }

    /// Applies the pointer handlers' queued flyout events, in order, at their input clock.
    fn drain_pending(&mut self, tx: &mut Tx) -> bool {
        let pending = std::mem::take(&mut *self.pickers().hover.pending.borrow_mut());
        let mut any = false;
        for p in pending {
            let changed = match p {
                Pending::RowMoved { id, active, point, flyout, clock } => self.flyout_event_at(Event::RowMoved { id: &id, active: active.as_deref(), point, flyout }, Some(clock), tx),
                Pending::RowLeft { onto, point, flyout, clock } => self.flyout_event_at(Event::RowLeft { onto, point, flyout }, Some(clock), tx),
                Pending::PointerOutside { point, flyout, clock } => self.flyout_event_at(Event::PointerOutside { point, flyout }, Some(clock), tx),
                Pending::Scrolled { key, point, clock } => self.flyout_event_at(Event::Scrolled { target: Some((&key, point)) }, Some(clock), tx),
                Pending::FlyoutEntered { clock } => self.flyout_event_at(Event::FlyoutEntered, Some(clock), tx),
            };
            any |= changed;
        }
        any
    }

    /// The pointer moved on the model row `key` (Desktop's row `onMouseMove`).
    fn model_row_moved(&mut self, key: &str, at: Point, tx: &mut Tx) {
        let h = &self.pickers().hover;
        if h.row_at.get() == Some(at) {
            return;
        }
        h.row_at.set(Some(at));
        let flyout = h.flyout.get();
        let items = self.picker_items_cached();
        let active = self.picker_active(&items);
        h.pending.borrow_mut().push(Pending::RowMoved { id: key.to_owned(), active, point: at, flyout, clock: tx.clock() });
        tx.live_only();
    }

    /// The pointer came onto (`inside`) or left the model row `key`. Onto it under a still
    /// pointer, the list scrolled it there (Desktop's `follow`); off it, the row the pointer
    /// enters, the flyout or anything else decides (Desktop's row `onMouseLeave`).
    fn model_row_hovered(&mut self, key: &str, inside: bool, tx: &mut Tx) {
        let pointer = self.pickers().hover.pointer.get();
        if inside {
            tx.instant();
            crate::popover::jump_highlight();
            if let Pointer::Still(point) = pointer
                && machine::follows_pointer(&self.pickers().hover.state)
            {
                let clock = tx.clock();
                self.pickers().hover.pending.borrow_mut().push(Pending::Scrolled { key: key.to_owned(), point, clock });
                tx.live_only();
            }
            return;
        }
        let Some(point) = pointer.point() else { return };
        let clock = tx.clock();
        match &self.pickers().hover.state {
            // Rune hears a row's move before the last row's leave, so an opening that has moved
            // on to the next row is that row's.
            State::Opening { id, .. } if id == key => {
                let flyout = self.pickers().hover.flyout.get();
                self.pickers().hover.pending.borrow_mut().push(Pending::RowLeft { onto: Onto::Outside, point, flyout, clock });
                tx.live_only();
            }
            State::Open { .. } | State::Aiming { .. } => onto(self, point, tx, move |s: &mut Self, onto, tx: &mut Tx| {
                let flyout = s.pickers().hover.flyout.get();
                s.pickers().hover.pending.borrow_mut().push(Pending::RowLeft { onto, point, flyout, clock });
                tx.live_only();
            }),
            _ => {}
        }
    }

    /// A wheel scroll over the list: the rows it brings under the pointer light.
    fn model_list_wheeled(&mut self, tx: &mut Tx) {
        self.flyout_event(Event::Wheel, tx);
    }

    /// The arrow keys moved the highlight, the query changed, a favorite was toggled or an
    /// effort staged from the keyboard: the flyout shows beside the highlighted row, if any.
    fn model_list_keyed(&mut self) {
        self.model_keyed(&mut Tx::default());
    }

    /// [`ModelHover::model_list_keyed`] in a handler that commits what it changes.
    fn model_keyed(&mut self, tx: &mut Tx) {
        let items = self.picker_items_cached();
        let id = self.picker_active(&items);
        self.flyout_event(Event::Keyboard { id: id.as_deref() }, tx);
    }

    /// The flyout's row moved or went without the pointer: it closes, and nothing opens at once.
    fn model_flyout_dismissed(&mut self, tx: &mut Tx) {
        self.flyout_event(Event::Dismissed, tx);
    }

    /// The pointer anywhere in the window (Desktop's document `pointermove`): off the rows and
    /// the flyout, leaving the triangle closes the flyout.
    fn model_pointer_moved(&mut self, at: Point, tx: &mut Tx) {
        let h = &self.pickers().hover;
        if h.pointer.get().point() != Some(at) {
            h.pointer.set(Pointer::Moved(at));
        }
        if h.flyout_model().is_none() {
            return;
        }
        let clock = tx.clock();
        onto(self, at, tx, move |s: &mut Self, onto, tx: &mut Tx| {
            if onto == Onto::Outside {
                let flyout = s.pickers().hover.flyout.get();
                s.pickers().hover.pending.borrow_mut().push(Pending::PointerOutside { point: at, flyout, clock });
                tx.live_only();
            }
        });
    }

    /// Opens the model `key`'s flyout beside its row at once, or closes it when it's open (the
    /// storybook's O; Desktop's flyout opens only on hover).
    fn pin_effort_flyout(&mut self, key: &str, tx: &mut Tx) {
        if self.pickers().hover.flyout_model() == Some(key) {
            return self.flyout_event(Event::Dismissed, tx);
        }
        let point = self.pickers().hover.pointer.get().point().unwrap_or_default();
        self.flyout_event(Event::Scrolled { target: Some((key, point)) }, tx);
    }
}

impl<S: PickerHost + 'static> ModelHover for S {}

/// Fires the flyout's due timer, follows the query and the results, and closes a flyout whose
/// row left the results or moved with the window.
pub fn poll<S: PickerHost + 'static>(s: &mut S, now: f64, tx: &mut Tx) -> bool {
    // The catalog may have moved since the last frame; refresh its search text here, in the
    // poll, so the view that reads it stays a pure read.
    s.pickers().sync_search();
    let acted = s.drain_pending(tx);
    if s.pickers().open() != Some(Kind::Model) {
        return acted;
    }
    // What the pointer did, it did in the input before this frame.
    let h = &s.pickers().hover;
    let pointer = h.pointer.get();
    if let Pointer::Moved(p) = pointer {
        h.pointer.set(Pointer::Still(p));
    }
    let group = {
        let h = &s.pickers().hover;
        let headers = h.list_scroll.headers.borrow();
        group_at(&headers, h.list_scroll.offset.get())
    };
    // In the pinned header's fade zone (the next header within 16 pt of the top), the
    // overlay's opacity follows the offset, so a still-scrolling frame rebuilds it.
    let fading = {
        let h = &s.pickers().hover;
        let headers = h.list_scroll.headers.borrow();
        let offset = h.list_scroll.offset.get();
        group.is_some_and(|gi| {
            let (_, height, _, _) = headers[gi];
            headers.get(gi + 1).is_some_and(|(nt, _, _, _)| nt - offset - height < 16.0)
        }) && h.list_prev_offset.get() != s.pickers().hover.list_scroll.offset.get()
    };
    s.pickers().hover.list_prev_offset.set(s.pickers().hover.list_scroll.offset.get());
    let regrouped = s.pickers().hover.list_group.get() != group;
    if regrouped {
        s.pickers().hover.list_group.set(group);
    }
    let items = s.picker_items_cached();
    // The cached items' identity stands in for their content: a new Rc means the query, the
    // catalog, the prefs or the locale changed since the last reveal.
    let rows = (Rc::as_ptr(&items) as u64) ^ (items.len() as u64);
    let (fresh, changed) = {
        let revealed = s.pickers().hover.revealed.borrow();
        let text = s.pickers().search.text.as_str();
        (
            revealed.as_ref().is_none_or(|(q, _)| q != text),
            revealed.as_ref().is_some_and(|(q, r)| q == text && *r != rows),
        )
    };
    if fresh {
        // A new query starts from its first row at the top, the flyout beside it
        // (`search-list.tsx:132-140`, `select-dialog.tsx:689-692`); so does the dialog opening.
        s.model_keyed(tx);
        s.pickers_mut().hover.navigated = false;
        s.pickers().hover.list_scroll.offset.set(0.0);
        s.pickers().hover.list_group.set(None);
        tx.scroll_to_y("picker-scroll", 0.0);
    } else if changed {
        // Results that land later for the same query bring the lit row back into view, unless
        // it's the first, which shows from the top. A row the pointer lit leaves the list where
        // it is (`search-list.tsx`: `pointed === key`, opencode#65649): the flyout's Unfavorite
        // moves its row to its group, and the list does not follow it.
        let active = s.picker_active(&items);
        let pointed = active.as_deref().is_some_and(|a| s.pickers().active.pointed(a));
        match active.filter(|a| items.first().is_some_and(|i| i.key != *a)) {
            _ if pointed => {}
            Some(key) => tx.scroll_into_view_in("picker-scroll", format!("option-{key}")),
            None => tx.scroll_to_y("picker-scroll", 0.0),
        }
        // The keys' flyout follows the highlight onto the rows that landed (`onActive`).
        if machine::keyboard_driven(&s.pickers().hover.state) {
            s.model_keyed(tx);
        }
    }
    {
        let query = s.pickers().search.text.clone();
        let mut slot = s.pickers().hover.revealed.borrow_mut();
        if slot.as_ref() != Some(&(query.clone(), rows)) {
            *slot = Some((query, rows));
        }
    }
    // The flyout's row left the results, such as when the models change.
    if let Some(model) = s.pickers().hover.flyout_model()
        && !items.iter().any(|i| i.key == model)
    {
        s.model_flyout_dismissed(tx);
    }
    let Some((kind, attempt)) = s.pickers().hover.timer_due(now, tx) else { return acted || regrouped || fading || fresh || changed };
    let point = s.pickers().hover.pointer.get().point();
    let event = match kind {
        Timer::Open => Event::OpenDue { attempt },
        Timer::Aim => Event::AimDue { attempt, point },
        Timer::Warm => Event::WarmExpired { attempt },
    };
    s.flyout_event(event, tx);
    true
}

/// The model list's row `key`: the pointer moving on it lights it and opens its efforts.
pub fn row<S: PickerHost + 'static>(e: El, key: &str) -> El {
    let (moved, hovered) = (key.to_owned(), key.to_owned());
    e.on_pointer_move_local(move |s: &mut S, p: PointerEvent, tx: &mut Tx| s.model_row_moved(&moved, [p.window_x, p.window_y], tx))
        .on_hover_change(move |s: &mut S, inside, tx: &mut Tx| s.model_row_hovered(&hovered, inside, tx))
}

/// The model list's scroll: where it draws, and a wheel scroll lighting the rows it brings under
/// the pointer. The list moving (Desktop's window `resize`) closes the flyout, which was placed
/// beside its row.
pub fn scroll<S: PickerHost + 'static>(e: El) -> El {
    e.on_drawn_layout_tx(|s: &mut S, r, tx: &mut Tx| {
        let was = s.pickers().hover.list.replace(Some(r));
        if was.is_some_and(|w| w != r) {
            s.model_flyout_dismissed(tx);
        }
    })
    .on_wheel(|s: &mut S, _, tx: &mut Tx| {
        s.model_list_wheeled(tx);
        false
    })
}

/// The flyout: where it draws, and the pointer reaching it.
pub fn flyout<S: PickerHost + 'static>(e: El) -> El {
    e.on_drawn_layout_tx(|s: &mut S, r, tx: &mut Tx| {
        s.pickers().hover.flyout.set(Some(r));
        tx.live_only();
    })
    .on_hover_change(|s: &mut S, inside, tx: &mut Tx| {
        if inside {
            let clock = tx.clock();
            s.pickers().hover.pending.borrow_mut().push(Pending::FlyoutEntered { clock });
            tx.live_only();
        }
    })
}

/// One of the flyout's options: the pointer on it lights it.
pub fn option_hovered<S: PickerHost>(s: &mut S, option: &str, inside: bool) {
    let h = &mut s.pickers_mut().hover;
    let Some(model) = h.flyout_model().map(str::to_owned) else { return };
    if inside {
        h.lit = Some((model, option.to_owned()));
    } else if h.lit() == Some(option) {
        h.lit = None;
    }
}

/// The layer under the open list: the pointer leaving the rows, the flyout and the triangle
/// closes the flyout.
pub fn watch<S: PickerHost + 'static>(e: El) -> El {
    e.on_pointer_move_local(|s: &mut S, p: PointerEvent, tx: &mut Tx| s.model_pointer_moved([p.window_x, p.window_y], tx))
}
