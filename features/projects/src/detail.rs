//! Memoized display-only inputs for Home's selected-project detail: the bounded top-level
//! file listing, the tab-group plurality result, and the session-title list. All live behind interior mutability
//! (like navigation's `shelf_measured`/`session_cache` cells) so a render can read them
//! through `&ProjectsState` without bumping the tracked state version or rebuilding.

use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use crate::ProjectsInner;

/// Recently listed directories kept for the file section; each entry holds at most
/// [`MAX_INSPECTED`] names.
const MAX_FILE_DIRECTORIES: usize = 4;
/// Top-level entries inspected per listing, as Home's detail showed before memoizing.
const MAX_INSPECTED: usize = 512;
/// Minimum gap between directory `stat` checks: steady-state renders serve the cache with
/// version/instant compares only, so per-frame cost is zero filesystem syscalls.
const STAT_THROTTLE: Duration = Duration::from_secs(2);

/// Home project-detail memos: a short directory listing cache, the last groups result, and
/// the last session-title list. All three live behind interior mutability (like navigation's
/// `shelf_measured`/`session_cache` cells) so a render can read them through `&ProjectsState`
/// without bumping the tracked state version or rebuilding.
#[derive(Default)]
pub struct DetailCache {
    /// `(directory, directory mtime, entries, total inspected, last stat check)`, most recent first.
    files: VecDeque<(String, SystemTime, Rc<Vec<(String, bool)>>, usize, Instant)>,
    /// `(version-stamp key, (group key, group name) pairs for one project)` from the last compute.
    groups: Option<(u64, Rc<Vec<(String, String)>>)>,
    /// `(sessions version, projects-state version, project id, titles newest-first, total)`
    /// from the last session-list compute.
    sessions: Option<(u64, u64, String, Rc<Vec<String>>, usize)>,
}

/// Cheap version-stamp key for the groups plurality: the inputs that can change it are the
/// window's tabs, its sessions (member project detection runs through the session funnel),
/// and the projects state (manual group assignments). No content hashing per render; the
/// plurality itself is recomputed only when one of these versions moves.
pub fn groups_stamp(tabs_ver: u64, sessions_ver: u64, state_ver: u64, project_id: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tabs_ver.hash(&mut h);
    sessions_ver.hash(&mut h);
    state_ver.hash(&mut h);
    project_id.hash(&mut h);
    h.finish()
}

/// Top-level entries of `dir`: folders first, then name; at most 512 inspected, `total` counted.
fn bounded_listing(dir: &str) -> Option<(Rc<Vec<(String, bool)>>, usize)> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut total = 0usize;
    for entry in rd {
        if total >= MAX_INSPECTED {
            break;
        }
        let Ok(entry) = entry else { continue };
        total += 1;
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        out.push((entry.file_name().to_string_lossy().into_owned(), is_dir));
    }
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    Some((Rc::new(out), total))
}

impl ProjectsInner {
    /// The bounded listing of `dir`, cached by `(directory, directory mtime)` with a
    /// throttled `stat`: a top-level listing changes iff the directory mtime changes, and
    /// steady-state renders within [`STAT_THROTTLE`] of the last check serve the cache with
    /// no filesystem syscall at all. An unreadable directory yields `None` (the section is
    /// omitted). Folders sort first, then case-insensitive name order; at most
    /// [`MAX_INSPECTED`] entries inspected.
    pub fn detail_files(&self, dir: &str) -> Option<(Rc<Vec<(String, bool)>>, usize)> {
        let now = Instant::now();
        if let Some((_, _, entries, total, _)) = self
            .detail_cache
            .borrow()
            .files
            .iter()
            .find(|(d, _, _, _, checked)| d == dir && now.duration_since(*checked) < STAT_THROTTLE)
        {
            return Some((entries.clone(), *total));
        }
        let mtime = std::fs::metadata(dir).ok().and_then(|m| m.modified().ok());
        let Some(mtime) = mtime else { return bounded_listing(dir) };
        // Clone out of the borrow before `touch_files_checked` takes `borrow_mut`: the `Ref`
        // from the lookup lives to the end of this `if let`, so borrowing mutably inside it
        // would panic on every cache hit.
        let cached = self
            .detail_cache
            .borrow()
            .files
            .iter()
            .find(|(d, t, _, _, _)| d == dir && *t == mtime)
            .map(|(_, _, entries, total, _)| (entries.clone(), *total));
        if let Some((entries, total)) = cached {
            self.touch_files_checked(dir, mtime, now);
            return Some((entries, total));
        }
        let out = bounded_listing(dir)?;
        let mut cache = self.detail_cache.borrow_mut();
        cache.files.retain(|(d, t, _, _, _)| !(d == dir && *t == mtime));
        cache.files.push_front((dir.to_owned(), mtime, out.0.clone(), out.1, now));
        cache.files.truncate(MAX_FILE_DIRECTORIES);
        Some(out)
    }

    /// Records a fresh `stat` check for a cached `(directory, mtime)` entry without relisting.
    fn touch_files_checked(&self, dir: &str, mtime: SystemTime, now: Instant) {
        let mut cache = self.detail_cache.borrow_mut();
        if let Some(slot) = cache.files.iter_mut().find(|(d, t, _, _, _)| d == dir && *t == mtime) {
            slot.4 = now;
        }
    }

    /// The project's session titles newest-first plus the total count, cached under
    /// `(sessions version, projects-state version, project id)`: the filter runs the
    /// detection funnel and the recency sort only on a miss. `compute` must return titles
    /// in final display order with the untruncated total.
    pub fn detail_sessions(
        &self,
        sessions_ver: u64,
        state_ver: u64,
        project_id: &str,
        compute: impl FnOnce() -> (Vec<String>, usize),
    ) -> (Rc<Vec<String>>, usize) {
        if let Some((seen_ses, seen_st, seen_pid, hit, total)) = &self.detail_cache.borrow().sessions
            && *seen_ses == sessions_ver
            && *seen_st == state_ver
            && seen_pid == project_id
        {
            return (hit.clone(), *total);
        }
        let (titles, total) = compute();
        let out = Rc::new(titles);
        self.detail_cache.borrow_mut().sessions = Some((sessions_ver, state_ver, project_id.to_owned(), out.clone(), total));
        (out, total)
    }

    /// The plurality groups for one project, cached under a caller-supplied version-stamp
    /// key (see [`groups_stamp`]). `compute` runs only on a miss, so steady-state renders
    /// skip building tab metas/groups and hashing their contents entirely.
    pub fn detail_groups(&self, fingerprint: u64, compute: impl FnOnce() -> Vec<(String, String)>) -> Rc<Vec<(String, String)>> {
        if let Some((seen, hit)) = &self.detail_cache.borrow().groups
            && *seen == fingerprint
        {
            return hit.clone();
        }
        let computed = Rc::new(compute());
        self.detail_cache.borrow_mut().groups = Some((fingerprint, computed.clone()));
        computed
    }
}
