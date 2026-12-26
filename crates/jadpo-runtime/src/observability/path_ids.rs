//! The path a request takes (area 16, "Path IDs"; chunk E1): its route,
//! and each frame its route's action entered, recorded as each executor
//! tells its [`crate::Ctx`] what it runs, then written as a number and a
//! key by `jadpo_std::path_ids`, which `jadpo path` reads back against
//! the build's manifest.
//!
//! What a frame records is what `crate::paths` counts for a test, kept by
//! frame rather than added up: region 0's way, each segment after a cut,
//! the ways its loops' turns took, how it ended, and the first call from
//! each of its sites that entered a body. A frame entered with nothing
//! open is kept only when it is the route's action, so a retry of the
//! action after a concurrent change starts the path again, and anything
//! else the runtime runs with no frame open, a package's codec, is left
//! out with what it calls. A call from a site that already called in the
//! same frame isn't kept, nor what it calls, and a call to a callable
//! already open above it is kept as recursive, with nothing of its own.
//!
//! Recording costs a few additions and a frame record per call the
//! request makes; nothing is written until the request ends.

use jadpo_std::path_ids::{Called, Shape, Stop, Taken, Turned};

/// A request's path, written: its number and its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathId {
    /// The number, in decimal.
    pub path: String,
    /// `pk_` and sixteen hex digits.
    pub key: String,
}

/// A request a route answered, kept for a test: its route, the path it
/// took and how it was answered, which `jadpo test`'s path coverage
/// counts (area 17, "Coverage by path"; chunk E1b).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestRun {
    /// `POST /lobby`, as `jadpo routes` prints it.
    pub route: String,
    pub id: PathId,
    pub status: u16,
    /// Its failure's code, or the runtime's, when it was answered with one.
    pub code: Option<String>,
}

/// The paths a context keeps: its bodies' for a test's record (chunk
/// 9.3), and those of the requests it answers.
#[derive(Debug, Default)]
pub struct Tracked {
    pub(crate) test: Option<crate::paths::PathLog>,
    pub(crate) request: Recording,
    /// Whether each request answered is kept, for a test's path coverage,
    /// when the test keeps no record of its own (chunk E1b).
    pub(crate) keep_requests: bool,
}

impl Tracked {
    pub(crate) fn track_test(&mut self) {
        self.test = Some(crate::paths::PathLog::default());
    }

    /// Whether each request answered is kept: for a test's record, or for
    /// its path coverage.
    pub(crate) fn keeps_requests(&self) -> bool {
        self.test.is_some() || self.keep_requests
    }

    /// Whether anything is kept: a test's paths, or a request's.
    pub(crate) fn tracking(&self) -> bool {
        self.test.is_some() || self.request.recording()
    }

    #[inline(never)]
    pub(crate) fn enter(&mut self, callable: u32, site: u32) {
        if let Some(log) = &mut self.test {
            log.enter(callable);
        }
        self.request.enter(callable, site);
    }

    #[inline(never)]
    pub(crate) fn leave(&mut self, stopped: Option<u32>) {
        if let Some(log) = &mut self.test {
            log.leave();
        }
        self.request.leave(stopped);
    }

    #[inline(never)]
    pub(crate) fn branch(&mut self, region: u32, increment: u64) {
        if let Some(log) = &mut self.test {
            log.branch(region, increment);
        }
        self.request.branch(region, increment);
    }

    #[inline(never)]
    pub(crate) fn turn(&mut self, region: u32) {
        if let Some(log) = &mut self.test {
            log.turn(region);
        }
        self.request.turn(region);
    }

    #[inline(never)]
    pub(crate) fn turned(&mut self, region: u32) {
        if let Some(log) = &mut self.test {
            log.turned(region);
        }
        self.request.turned(region);
    }

    #[inline(never)]
    pub(crate) fn cut(&mut self, region: u32, site: u32) {
        if let Some(log) = &mut self.test {
            log.cut(region, site);
        }
        self.request.cut(region, site);
    }
}

/// What a context keeps of the paths of the requests it answers: the one
/// being recorded, the last written, and, for a test's record, each one
/// answered. Each hook is out of line, so the frames of the executors'
/// calls, which a WebAssembly module's stack holds one of per call deep,
/// keep no room for recording.
#[derive(Debug, Default)]
pub struct Recording {
    path: Option<RequestPath>,
    written: Option<Box<PathId>>,
    kept: Vec<RequestRun>,
}

impl Recording {
    /// Starts recording a request's path: see [`RequestPath::new`].
    #[inline(never)]
    pub(crate) fn start(&mut self, route: u32, routes: u32, key: &str, root: Option<u32>) {
        self.path = Some(RequestPath::new(route, routes, key, root));
        self.written = None;
    }

    /// Whether a request's path is being recorded.
    pub(crate) fn recording(&self) -> bool {
        self.path.is_some()
    }

    #[inline(never)]
    pub(crate) fn enter(&mut self, callable: u32, site: u32) {
        if let Some(path) = &mut self.path {
            path.enter(callable, site);
        }
    }

    #[inline(never)]
    pub(crate) fn leave(&mut self, stopped: Option<u32>) {
        if let Some(path) = &mut self.path {
            path.leave(stopped);
        }
    }

    #[inline(never)]
    pub(crate) fn branch(&mut self, region: u32, increment: u64) {
        if let Some(path) = &mut self.path {
            path.branch(region, increment);
        }
    }

    #[inline(never)]
    pub(crate) fn turn(&mut self, region: u32) {
        if let Some(path) = &mut self.path {
            path.turn(region);
        }
    }

    #[inline(never)]
    pub(crate) fn turned(&mut self, region: u32) {
        if let Some(path) = &mut self.path {
            path.turned(region);
        }
    }

    #[inline(never)]
    pub(crate) fn cut(&mut self, region: u32, site: u32) {
        if let Some(path) = &mut self.path {
            path.cut(region, site);
        }
    }

    /// The path written, once, from what was recorded.
    #[inline(never)]
    pub(crate) fn finish(&mut self, shapes: &[Shape]) -> Option<Box<PathId>> {
        if let Some(mut path) = self.path.take() {
            self.written = Some(Box::new(path.finish(shapes)));
        }
        self.written.clone()
    }

    pub(crate) fn written(&self) -> Option<&PathId> {
        self.written.as_deref()
    }

    /// The request whose route is `route` was answered with `status` and
    /// `code`: its path is kept when `keep`, and forgotten for the next.
    #[inline(never)]
    pub(crate) fn answered(&mut self, route: &str, answer: (u16, Option<&str>), keep: bool) {
        if let Some(id) = self.written.take()
            && keep
        {
            self.kept.push(RequestRun {
                route: route.to_string(),
                id: *id,
                status: answer.0,
                code: answer.1.map(str::to_string),
            });
        }
        self.path = None;
    }

    pub(crate) fn kept(&self) -> &[RequestRun] {
        &self.kept
    }
}

/// A region open in a kept frame.
#[derive(Clone, Copy, Debug)]
struct Region {
    region: u32,
    sum: u64,
    /// Region 0's segment open now: the site of the statement it began
    /// after, `None` for the first.
    after: Option<u32>,
    /// A turn's region cut after a statement: only its first segment is
    /// kept, so what it adds after the cut isn't.
    cut: bool,
}

#[derive(Debug)]
enum Open {
    /// A frame whose path is kept, at its place in the frames.
    Kept { at: usize, regions: Vec<Region> },
    /// A frame left out, with everything it calls.
    Skipped,
}

/// A request's path while it is answered.
#[derive(Debug)]
pub(crate) struct RequestPath {
    route: u32,
    routes: u32,
    key: String,
    /// The callable the route's action is, when it runs one.
    root: Option<u32>,
    frames: Vec<Taken>,
    open: Vec<Open>,
}

impl RequestPath {
    /// The path of a request that took route `route` of `routes`, keyed
    /// `key`, whose action, when it runs one, is callable `root`.
    pub fn new(route: u32, routes: u32, key: &str, root: Option<u32>) -> RequestPath {
        RequestPath {
            route,
            routes,
            key: key.to_string(),
            root,
            frames: Vec::new(),
            open: Vec::new(),
        }
    }

    /// Callable `callable` is entered from site `site` of the frame open
    /// now.
    pub fn enter(&mut self, callable: u32, site: u32) {
        let Some(top) = self.open.last() else {
            if Some(callable) == self.root {
                // The action, again after a concurrent change: its path
                // is the last run's.
                self.frames.clear();
                self.frames.push(Taken::new(callable));
                self.open.push(kept(0));
            } else {
                self.open.push(Open::Skipped);
            }
            return;
        };
        let Open::Kept { at, .. } = top else {
            self.open.push(Open::Skipped);
            return;
        };
        let parent = *at;
        let Some(caller) = self.frames.get(parent) else {
            self.open.push(Open::Skipped);
            return;
        };
        if caller.calls.iter().any(|(from, _)| *from == site) {
            self.open.push(Open::Skipped);
            return;
        }
        let above = self.open.iter().any(|open| match open {
            Open::Kept { at, .. } => {
                self.frames.get(*at).map(|frame| frame.callable) == Some(callable)
            }
            Open::Skipped => false,
        });
        if above {
            if let Some(caller) = self.frames.get_mut(parent) {
                caller.calls.push((site, Called::Recursive));
            }
            self.open.push(Open::Skipped);
            return;
        }
        let child = self.frames.len();
        self.frames.push(Taken::new(callable));
        if let Some(caller) = self.frames.get_mut(parent) {
            caller.calls.push((site, Called::Frame(child)));
        }
        self.open.push(kept(child));
    }

    /// The frame open now is left, having run to its end or returned, or
    /// stopped at `stopped`: a site of it, or `Frame::ENTRY`.
    pub fn leave(&mut self, stopped: Option<u32>) {
        let Some(Open::Kept { at, regions }) = self.open.pop() else {
            return;
        };
        let Some(frame) = self.frames.get_mut(at) else {
            return;
        };
        for region in regions.into_iter().rev() {
            close(frame, region);
        }
        frame.stop = match stopped {
            None => Stop::Ran,
            Some(crate::Frame::ENTRY) => Stop::Entry,
            Some(site) => Stop::At(site),
        };
    }

    /// The frame open now and its open regions, `region` and those
    /// opened after it closed first; `None` when it isn't kept or
    /// `region` isn't open in it.
    fn region(&mut self, region: u32) -> Option<&mut Region> {
        let Some(Open::Kept { at, regions }) = self.open.last_mut() else {
            return None;
        };
        let found = regions.iter().rposition(|open| open.region == region)?;
        if let Some(frame) = self.frames.get_mut(*at) {
            while regions.len() > found + 1 {
                if let Some(inner) = regions.pop() {
                    close(frame, inner);
                }
            }
        }
        regions.get_mut(found)
    }

    /// Taking a branch adds `increment` to `region`'s way.
    pub fn branch(&mut self, region: u32, increment: u64) {
        if let Some(open) = self.region(region)
            && !open.cut
        {
            open.sum = open.sum.wrapping_add(increment);
        }
    }

    /// A turn of `region` starts.
    pub fn turn(&mut self, region: u32) {
        if let Some(Open::Kept { regions, .. }) = self.open.last_mut() {
            regions.push(Region {
                region,
                sum: 0,
                after: None,
                cut: false,
            });
        }
    }

    /// A turn of `region` ran to its end.
    pub fn turned(&mut self, region: u32) {
        if self.region(region).is_none() {
            return;
        }
        let Some(Open::Kept { at, regions }) = self.open.last_mut() else {
            return;
        };
        if let (Some(open), Some(frame)) = (regions.pop(), self.frames.get_mut(*at)) {
            close(frame, open);
        }
    }

    /// `region`'s way so far ends as a segment after statement `site`.
    pub fn cut(&mut self, region: u32, site: u32) {
        let Some(open) = self.region(region) else {
            return;
        };
        if region != 0 {
            open.cut = true;
            return;
        }
        let ended = (open.after, std::mem::take(&mut open.sum));
        open.after = Some(site);
        if let Some(Open::Kept { at, .. }) = self.open.last()
            && let Some(frame) = self.frames.get_mut(*at)
        {
            frame.segments.push(ended);
        }
    }

    /// The path written, every frame still open closed first as stopped
    /// at its entry, read with each callable's shape.
    pub fn finish(&mut self, shapes: &[Shape]) -> PathId {
        while !self.open.is_empty() {
            self.leave(Some(crate::Frame::ENTRY));
        }
        let (path, key) =
            jadpo_std::path_ids::write((self.route, self.routes, &self.key), &self.frames, shapes);
        PathId { path, key }
    }
}

fn kept(at: usize) -> Open {
    Open::Kept {
        at,
        regions: vec![Region {
            region: 0,
            sum: 0,
            after: None,
            cut: false,
        }],
    }
}

/// Closes `region` of `frame`: region 0's way so far is its last
/// segment's, a turn's one more way its region's turns took.
fn close(frame: &mut Taken, region: Region) {
    if region.region == 0 {
        frame.segments.push((region.after, region.sum));
        return;
    }
    match frame.turns.iter_mut().find(|(at, _)| *at == region.region) {
        Some((_, turned)) => turned.took(region.sum),
        None => {
            let mut turned = Turned::default();
            turned.took(region.sum);
            frame.turns.push((region.region, turned));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jadpo_std::path_ids::{Number, Shapes, read};

    struct ByNumber<'a>(&'a [Shape]);

    impl Shapes for ByNumber<'_> {
        type Callable = u32;

        fn shape(&self, callable: &u32) -> Option<&Shape> {
            self.0.get(*callable as usize)
        }

        fn callee(&self, callable: &u32, call: usize) -> Option<u32> {
            self.0
                .get(*callable as usize)?
                .calls
                .get(call)
                .map(|(_, callee)| *callee)
        }
    }

    fn shapes() -> Vec<Shape> {
        vec![
            Shape {
                sites: 20,
                ways: 4,
                cuts: vec![(10, 3)],
                turns: vec![(6, 2)],
                calls: vec![(4, 1), (7, 1), (12, 0)],
                identity: 1,
            },
            Shape {
                sites: 3,
                ways: 2,
                cuts: Vec::new(),
                turns: Vec::new(),
                calls: Vec::new(),
                identity: 2,
            },
        ]
    }

    /// What the executors tell the context, kept frame by frame: the
    /// first call from a site, each loop's ways, a cut's segments, a
    /// recursive call, and how each frame ended.
    #[test]
    fn a_request_keeps_each_frame_it_ran() {
        let mut path = RequestPath::new(1, 2, "route POST /todos", Some(0));
        // Something before the action, with no frame open: left out.
        path.enter(1, crate::Frame::ENTRY);
        path.branch(0, 1);
        path.leave(None);
        path.enter(0, crate::Frame::ENTRY);
        path.branch(0, 2);
        path.enter(1, 4);
        path.branch(0, 1);
        path.leave(None);
        for way in [1, 0, 1] {
            path.turn(6);
            path.branch(6, way);
            // The second call from site 7 isn't kept.
            path.enter(1, 7);
            path.leave(None);
            path.turned(6);
        }
        path.cut(0, 10);
        path.branch(0, 2);
        path.enter(0, 12);
        path.leave(Some(3));
        path.leave(Some(12));
        let id = path.finish(&shapes());
        let back = read(
            &Number::parse(&id.path).expect("decimal"),
            2,
            |at| (at == 1).then(|| ("route POST /todos".to_string(), Some(0))),
            &ByNumber(&shapes()),
        )
        .expect("read");
        assert_eq!(back.key, id.key);
        let root = back.root.expect("the action");
        assert_eq!(root.own.stop, Stop::At(12));
        assert_eq!(root.own.segments, vec![Some(2), Some(2)]);
        assert_eq!(root.own.turns, vec![jadpo_std::path_ids::Turns::Set(0b11)]);
        assert_eq!(root.own.ran, vec![true, true, true]);
        let calls: Vec<(usize, bool)> = root
            .calls
            .iter()
            .map(|(place, frame)| (*place, frame.is_some()))
            .collect();
        assert_eq!(calls, [(0, true), (1, true), (2, false)]);
        assert_eq!(
            root.calls[0]
                .1
                .as_ref()
                .map(|frame| frame.own.segments.clone()),
            Some(vec![Some(1)])
        );
    }

    /// An action run again from its start keeps only its last run.
    #[test]
    fn a_retried_action_keeps_its_last_run() {
        let mut path = RequestPath::new(0, 1, "route POST /todos", Some(1));
        path.enter(1, crate::Frame::ENTRY);
        path.branch(0, 1);
        path.leave(Some(2));
        path.enter(1, crate::Frame::ENTRY);
        path.leave(None);
        let once = path.finish(&shapes());
        let mut again = RequestPath::new(0, 1, "route POST /todos", Some(1));
        again.enter(1, crate::Frame::ENTRY);
        again.leave(None);
        assert_eq!(again.finish(&shapes()), once);
    }
}
