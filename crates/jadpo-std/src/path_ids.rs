//! Path IDs (area 16, "Path IDs"; chunk E1): the number a request's path
//! is written as, and its key, made the same way by the runtime that
//! records the path and by `jadpo path`, which reads it back against the
//! build's manifest.
//!
//! A path is the route a request took, and each frame its route's action
//! entered: how the frame ended, the way its body went (Ball–Larus, as
//! `jadpo_graph::paths` numbers it), the ways each loop's turns took, and
//! which of its calls ran, each call that ran a frame of its own in
//! turn. Each of these is a digit with a radix the build decides
//! ([`Shape`]), and the digits, in that order, make one number in mixed
//! radix: the first digit is the number's remainder by the first radix,
//! and so on. So reading the number back needs only the build: each
//! digit read says what the next radix is.
//!
//! - **The route** is the request's route's place in the route table,
//!   then whether its action ran.
//! - **A frame** is how it ended ([`Stop`]): it ran to its end or
//!   returned, or it stopped at a site, or at its entry; then region 0's
//!   way from its start and each later segment's, each segment after a
//!   cut ([`Shape::cuts`]) only once a presence digit says it was
//!   reached; then, for each region opened per turn ([`Shape::turns`]),
//!   the set of ways its turns took when it has at most [`SET_MOST`],
//!   else its first turn's; then a digit for each site that enters a body
//!   ([`Shape::calls`]), whether it ran; then each call that ran, in that
//!   order, as a frame. A call from a site that already called once in
//!   the same frame isn't kept (a loop's turns record which ways they
//!   took, not how often), and a call to a callable already on the path
//!   above it is kept as having run, with nothing of its own: a recursive
//!   call records the path of its first entry.
//!
//! The key is a hash of the route's key and, frame by frame in the same
//! order, each frame's callable's identity (its key and content digest)
//! and its own digits: the same path through the same code has the same
//! key in any build, and an edit inside a declaration changes it.

use serde::Serialize;

/// The most ways a turn's region may have for its loop to record each way
/// its turns took, as a set; a region with more records only its first
/// turn's way.
pub const SET_MOST: u64 = 63;

/// What one callable's frame is read as: the radix of each digit it
/// writes. The plan makes one for each callable with a body.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Shape {
    /// How many sites its body has: where a frame stopped is a site's
    /// number.
    pub sites: u32,
    /// How many ways run through region 0 from its start to its end or
    /// its first cut; 0 when it has too many to number, and records none.
    pub ways: u64,
    /// Each statement of region 0 after which its way so far ends as a
    /// segment of its own, in order: its site, and how many ways run from
    /// there to the next cut or the end.
    pub cuts: Vec<(u32, u64)>,
    /// Each region opened per turn, a `for`'s body's or an inline
    /// function's, in region order: its number, and how many ways run
    /// through it from its start; 0 when it can't be numbered.
    pub turns: Vec<(u32, u64)>,
    /// Each site that enters a callable with a body, in site order, with
    /// the callable it enters by number.
    pub calls: Vec<(u32, u32)>,
    /// Its identity for a path's key: a hash of its identity key and its
    /// content digest.
    pub identity: u64,
}

/// How a frame ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stop {
    /// It ran to its end, or returned.
    Ran,
    /// It stopped at this site: a failure or a fault raised there, or one
    /// a call there stopped with.
    At(u32),
    /// It stopped at its entry, at no site.
    Entry,
}

/// The ways the turns of one region took, as they were run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Turned {
    /// Each way below 64 that a turn took, as a bit.
    pub bits: u64,
    /// The first turn's way.
    pub first: Option<u64>,
}

impl Turned {
    /// A turn took `way`.
    pub fn took(&mut self, way: u64) {
        if way < 64 {
            self.bits |= 1 << way;
        }
        if self.first.is_none() {
            self.first = Some(way);
        }
    }
}

/// What a frame's call from one of its sites ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Called {
    /// A frame of its own: its place in the path's frames.
    Frame(usize),
    /// A callable already on the path above it, whose path its first
    /// entry records.
    Recursive,
}

/// One frame as the runtime recorded it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    /// The callable it ran, by number.
    pub callable: u32,
    pub stop: Stop,
    /// Region 0's way: its first segment's sum, then each later
    /// segment's, by the site of the statement it began after.
    pub segments: Vec<(Option<u32>, u64)>,
    /// Each region opened per turn that ran, by number.
    pub turns: Vec<(u32, Turned)>,
    /// Each call it made that ran a body, by site, the first from each.
    pub calls: Vec<(u32, Called)>,
}

impl Taken {
    pub fn new(callable: u32) -> Taken {
        Taken {
            callable,
            stop: Stop::Ran,
            segments: Vec::new(),
            turns: Vec::new(),
            calls: Vec::new(),
        }
    }
}

/// What a loop's digit says of its turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Turns {
    /// Each way its turns took, as bits: none when it didn't turn.
    Set(u64),
    /// The first turn's way, when its region has more than [`SET_MOST`].
    First(Option<u64>),
    /// Its region couldn't be numbered: nothing is recorded.
    Unnumbered,
}

/// What one frame's own digits say.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Own {
    pub stop: Stop,
    /// Region 0's way from its start, then each later segment's, one for
    /// each of [`Shape::cuts`] in order; `None` for one not reached.
    /// Empty when region 0 has too many ways to number.
    pub segments: Vec<Option<u64>>,
    /// One for each of [`Shape::turns`], in order.
    pub turns: Vec<Turns>,
    /// Whether each of [`Shape::calls`] ran, in order.
    pub ran: Vec<bool>,
}

impl Own {
    /// What `taken` says, read as `shape` says.
    pub fn of(taken: &Taken, shape: &Shape) -> Own {
        let mut segments = Vec::new();
        if shape.ways > 0 {
            let first = taken
                .segments
                .iter()
                .find(|(after, _)| after.is_none())
                .map_or(0, |(_, way)| *way);
            segments.push(Some(first));
            for (site, _) in &shape.cuts {
                segments.push(
                    taken
                        .segments
                        .iter()
                        .find(|(after, _)| *after == Some(*site))
                        .map(|(_, way)| *way),
                );
            }
        }
        let turns = shape
            .turns
            .iter()
            .map(|&(region, ways)| {
                let turned = taken
                    .turns
                    .iter()
                    .find(|(at, _)| *at == region)
                    .map(|(_, turned)| *turned)
                    .unwrap_or_default();
                match ways {
                    0 | u64::MAX => Turns::Unnumbered,
                    ways if ways <= SET_MOST => Turns::Set(turned.bits),
                    _ => Turns::First(turned.first),
                }
            })
            .collect();
        let ran = shape
            .calls
            .iter()
            .map(|&(site, _)| taken.calls.iter().any(|(at, _)| *at == site))
            .collect();
        Own {
            stop: taken.stop,
            segments,
            turns,
            ran,
        }
    }

    /// Its digits, each with its radix, in the order they are written.
    pub fn digits(&self, shape: &Shape) -> Vec<(u64, u64)> {
        let mut out = Vec::new();
        let sites = u64::from(shape.sites);
        out.push((
            match self.stop {
                Stop::Ran => 0,
                Stop::At(site) if u64::from(site) < sites => u64::from(site) + 1,
                Stop::At(_) | Stop::Entry => sites + 1,
            },
            sites + 2,
        ));
        if shape.ways > 0 {
            let mut segments = self.segments.iter();
            out.push((segments.next().copied().flatten().unwrap_or(0), shape.ways));
            for ((_, ways), segment) in shape.cuts.iter().zip(segments) {
                match segment {
                    Some(way) => {
                        out.push((1, 2));
                        out.push((*way, *ways));
                    }
                    None => out.push((0, 2)),
                }
            }
        }
        for (&(_, ways), turns) in shape.turns.iter().zip(&self.turns) {
            match turns {
                Turns::Set(bits) => out.push((*bits, 1 << ways)),
                Turns::First(first) => out.push((first.map_or(0, |way| way + 1), ways + 1)),
                Turns::Unnumbered => {}
            }
        }
        for ran in &self.ran {
            out.push((u64::from(*ran), 2));
        }
        out
    }

    /// Reads a frame's own digits from `number`, as `shape` says; `None`
    /// when a digit is past its radix, which no recorded path writes.
    pub fn read(shape: &Shape, number: &mut Number) -> Option<Own> {
        let sites = u64::from(shape.sites);
        let stop = match number.take(sites + 2) {
            0 => Stop::Ran,
            at if at <= sites => Stop::At(u32::try_from(at - 1).ok()?),
            _ => Stop::Entry,
        };
        let mut segments = Vec::new();
        if shape.ways > 0 {
            segments.push(Some(number.take(shape.ways)));
            for (_, ways) in &shape.cuts {
                segments.push(match number.take(2) {
                    0 => None,
                    _ => Some(number.take(*ways)),
                });
            }
        }
        let mut turns = Vec::new();
        for &(_, ways) in &shape.turns {
            turns.push(match ways {
                0 | u64::MAX => Turns::Unnumbered,
                ways if ways <= SET_MOST => Turns::Set(number.take(1 << ways)),
                ways => Turns::First(match number.take(ways + 1) {
                    0 => None,
                    way => Some(way - 1),
                }),
            });
        }
        let ran = shape.calls.iter().map(|_| number.take(2) == 1).collect();
        Some(Own {
            stop,
            segments,
            turns,
            ran,
        })
    }
}

/// A path's number while it is written or read: a non-negative integer
/// of any size, as 64-bit limbs, least significant first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Number(Vec<u64>);

impl Number {
    pub fn zero() -> Number {
        Number(Vec::new())
    }

    pub fn is_zero(&self) -> bool {
        self.0.iter().all(|limb| *limb == 0)
    }

    /// `self * radix + digit`.
    pub fn push(&mut self, radix: u64, digit: u64) {
        let mut carry = u128::from(digit);
        for limb in &mut self.0 {
            let wide = u128::from(*limb) * u128::from(radix) + carry;
            *limb = wide as u64;
            carry = wide >> 64;
        }
        if carry > 0 {
            self.0.push(carry as u64);
        }
        self.trim();
    }

    /// Divides by `radix`, giving the remainder: the next digit. A radix
    /// of 0 or 1 gives 0 and leaves it as it is.
    pub fn take(&mut self, radix: u64) -> u64 {
        if radix <= 1 {
            return 0;
        }
        let mut rest: u128 = 0;
        for limb in self.0.iter_mut().rev() {
            let wide = (rest << 64) | u128::from(*limb);
            *limb = (wide / u128::from(radix)) as u64;
            rest = wide % u128::from(radix);
        }
        self.trim();
        rest as u64
    }

    fn trim(&mut self) {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
    }

    /// The number written from `digits`, each with its radix, the first
    /// least significant.
    pub fn from_digits(digits: &[(u64, u64)]) -> Number {
        let mut number = Number::zero();
        for &(digit, radix) in digits.iter().rev() {
            number.push(radix, digit.min(radix.saturating_sub(1)));
        }
        number
    }

    /// Its decimal digits, as a path is written.
    pub fn decimal(&self) -> String {
        const CHUNK: u64 = 10_000_000_000_000_000_000;
        if self.is_zero() {
            return "0".to_string();
        }
        let mut rest = self.clone();
        let mut chunks = Vec::new();
        while !rest.is_zero() {
            chunks.push(rest.take(CHUNK));
        }
        let mut out = String::new();
        for (at, chunk) in chunks.iter().rev().enumerate() {
            if at == 0 {
                out.push_str(&chunk.to_string());
            } else {
                out.push_str(&format!("{chunk:019}"));
            }
        }
        out
    }

    /// Reads decimal digits, as a path is written: `None` for anything
    /// else, or for a leading zero on anything but `0`, which no path is
    /// written with.
    pub fn parse(text: &str) -> Option<Number> {
        if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        if text.len() > 1 && text.starts_with('0') {
            return None;
        }
        let mut number = Number::zero();
        for byte in text.bytes() {
            number.push(10, u64::from(byte - b'0'));
        }
        Some(number)
    }
}

/// What reads a path's frames: each callable's shape, by whatever the
/// reader names a callable with.
pub trait Shapes {
    type Callable: Clone + PartialEq;
    fn shape(&self, callable: &Self::Callable) -> Option<&Shape>;
    /// The callable the call at `call`, a place in its shape's
    /// [`Shape::calls`], enters.
    fn callee(&self, callable: &Self::Callable, call: usize) -> Option<Self::Callable>;
}

/// One frame of a path read back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame<C> {
    pub callable: C,
    pub own: Own,
    /// For each call that ran, by its place in [`Shape::calls`]: its
    /// frame, or `None` for a recursive call, whose path its first entry
    /// records.
    pub calls: Vec<(usize, Option<Frame<C>>)>,
}

/// A path read back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read<C> {
    /// The route, by its place in the route table.
    pub route: u32,
    /// Its action's frame, when one ran.
    pub root: Option<Frame<C>>,
    pub key: String,
}

/// Why a number isn't a path of a build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// It names a route past the build's.
    Route,
    /// It names a frame whose callable the build doesn't hold.
    Callable,
    /// It is larger than any path through the build: digits are left.
    TooLarge,
}

/// A path's key: a hash of what it ran, made as its digits are written
/// or read.
struct Keyed(Vec<u8>);

impl Keyed {
    fn new(route: &str) -> Keyed {
        let mut bytes = b"jadpo path key 1\0".to_vec();
        bytes.extend_from_slice(&(route.len() as u64).to_le_bytes());
        bytes.extend_from_slice(route.as_bytes());
        Keyed(bytes)
    }

    fn frame(&mut self, identity: u64, digits: &[(u64, u64)]) {
        self.0.extend_from_slice(&identity.to_le_bytes());
        self.0
            .extend_from_slice(&(digits.len() as u64).to_le_bytes());
        for (digit, _) in digits {
            self.0.extend_from_slice(&digit.to_le_bytes());
        }
    }

    /// `pk_` and sixteen hex digits.
    fn finish(self) -> String {
        let hash = blake3::hash(&self.0);
        let hex: String = hash
            .as_bytes()
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("pk_{hex}")
    }
}

/// The number and key of the path that took route `route` of `routes`,
/// keyed `route_key`, whose frames are `frames`, the first its action's
/// when it ran, read with each callable's shape by number.
pub fn write(
    (route, routes, route_key): (u32, u32, &str),
    frames: &[Taken],
    shapes: &[Shape],
) -> (String, String) {
    let mut digits = vec![(u64::from(route), u64::from(routes))];
    let mut keyed = Keyed::new(route_key);
    match frames.first() {
        Some(root) if shapes.get(root.callable as usize).is_some() => {
            digits.push((1, 2));
            write_frame(frames, 0, shapes, &mut digits, &mut keyed);
        }
        _ => digits.push((0, 2)),
    }
    (Number::from_digits(&digits).decimal(), keyed.finish())
}

fn write_frame(
    frames: &[Taken],
    at: usize,
    shapes: &[Shape],
    digits: &mut Vec<(u64, u64)>,
    keyed: &mut Keyed,
) {
    let Some(taken) = frames.get(at) else {
        return;
    };
    let Some(shape) = shapes.get(taken.callable as usize) else {
        return;
    };
    let mut own = Own::of(taken, shape);
    // A call kept as a frame of another callable than its site's is
    // nothing this build can read back: it is written as not run.
    let mut children = Vec::new();
    for (place, &(site, callee)) in shape.calls.iter().enumerate() {
        let called = taken
            .calls
            .iter()
            .find(|(from, _)| *from == site)
            .map(|(_, called)| *called);
        match called {
            Some(Called::Frame(child))
                if frames.get(child).map(|frame| frame.callable) == Some(callee)
                    && shapes.get(callee as usize).is_some() =>
            {
                children.push(child);
            }
            Some(Called::Recursive) => {}
            _ => {
                if let Some(ran) = own.ran.get_mut(place) {
                    *ran = false;
                }
            }
        }
    }
    let own_digits = own.digits(shape);
    keyed.frame(shape.identity, &own_digits);
    digits.extend(own_digits);
    for child in children {
        write_frame(frames, child, shapes, digits, keyed);
    }
}

/// Reads `number` as a path through a build whose route table has
/// `routes` routes: `route(n)` gives route `n`'s key and the callable its
/// action is, when it runs one.
pub fn read<S: Shapes>(
    number: &Number,
    routes: u32,
    route: impl Fn(u32) -> Option<(String, Option<S::Callable>)>,
    shapes: &S,
) -> Result<Read<S::Callable>, Unread> {
    let mut rest = number.clone();
    let at = rest.take(u64::from(routes));
    let at = u32::try_from(at).map_err(|_| Unread::Route)?;
    if at >= routes {
        return Err(Unread::Route);
    }
    let (key, runs) = route(at).ok_or(Unread::Route)?;
    let mut keyed = Keyed::new(&key);
    let root = match rest.take(2) {
        0 => None,
        _ => {
            let callable = runs.ok_or(Unread::Callable)?;
            let mut above = Vec::new();
            Some(read_frame(
                callable, &mut rest, shapes, &mut keyed, &mut above,
            )?)
        }
    };
    if !rest.is_zero() {
        return Err(Unread::TooLarge);
    }
    Ok(Read {
        route: at,
        root,
        key: keyed.finish(),
    })
}

fn read_frame<S: Shapes>(
    callable: S::Callable,
    number: &mut Number,
    shapes: &S,
    keyed: &mut Keyed,
    above: &mut Vec<S::Callable>,
) -> Result<Frame<S::Callable>, Unread> {
    let shape = shapes.shape(&callable).ok_or(Unread::Callable)?;
    let own = Own::read(shape, number).ok_or(Unread::TooLarge)?;
    keyed.frame(shape.identity, &own.digits(shape));
    above.push(callable.clone());
    let mut calls = Vec::new();
    for (place, ran) in own.ran.iter().enumerate() {
        if !ran {
            continue;
        }
        let callee = shapes.callee(&callable, place).ok_or(Unread::Callable)?;
        if above.contains(&callee) {
            calls.push((place, None));
            continue;
        }
        let frame = read_frame(callee, number, shapes, keyed, above)?;
        calls.push((place, Some(frame)));
    }
    above.pop();
    Ok(Frame {
        callable,
        own,
        calls,
    })
}

/// A webhook's place in a path's table (area 16, "Path IDs"; chunk E1c):
/// after the routes, each webhook a program receives has one place for
/// the requests it answers without the app's code, then one for each
/// action its `replies:` names, in the order its events first name them.
/// Each is keyed as the route table keys a generated route, `route POST
/// /webhooks/payments`, so a request's path names the webhook it reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebhookPlace<'a> {
    /// The webhook, by its place in the program's webhooks.
    pub webhook: usize,
    /// `route POST /webhooks/payments`.
    pub key: String,
    /// The action answering its event, by identity key, for a reply's
    /// place.
    pub action: Option<&'a str>,
}

/// The key a webhook's places have: `route POST /` and its segments.
pub fn webhook_key(segments: &[String]) -> String {
    let mut out = String::from("route POST ");
    for segment in segments {
        out.push('/');
        out.push_str(segment);
    }
    if segments.is_empty() {
        out.push('/');
    }
    out
}

/// Each webhook's places, in order: see [`WebhookPlace`].
pub fn webhook_places(webhooks: &[crate::provider::WebhookPlan]) -> Vec<WebhookPlace<'_>> {
    let mut out = Vec::new();
    for (at, webhook) in webhooks.iter().enumerate() {
        let key = webhook_key(&webhook.segments);
        out.push(WebhookPlace {
            webhook: at,
            key: key.clone(),
            action: None,
        });
        for action in reply_actions(webhook) {
            out.push(WebhookPlace {
                webhook: at,
                key: key.clone(),
                action: Some(action),
            });
        }
    }
    out
}

/// The actions a webhook's `replies:` names, each once, in the order its
/// events first name them.
fn reply_actions(webhook: &crate::provider::WebhookPlan) -> Vec<&str> {
    let mut actions: Vec<&str> = Vec::new();
    for event in &webhook.events {
        if let Some(reply) = &event.reply
            && !actions.contains(&reply.action.as_str())
        {
            actions.push(&reply.action);
        }
    }
    actions
}

/// How many places [`webhook_places`] gives, counted without keying them,
/// for each request a route answers.
pub fn webhook_place_count(webhooks: &[crate::provider::WebhookPlan]) -> u32 {
    let mut count = 0u32;
    for webhook in webhooks {
        let actions = u32::try_from(reply_actions(webhook).len()).unwrap_or(u32::MAX);
        count = count.saturating_add(1).saturating_add(actions);
    }
    count
}

/// The place, among the webhooks' places, of webhook `at`'s requests
/// answered by `action`, or without the app's code when `None`.
pub fn webhook_place(
    webhooks: &[crate::provider::WebhookPlan],
    at: usize,
    action: Option<&str>,
) -> Option<u32> {
    let mut place = 0u32;
    for (index, webhook) in webhooks.iter().enumerate() {
        let actions = reply_actions(webhook);
        if index == at {
            return match action {
                None => Some(place),
                Some(action) => actions
                    .iter()
                    .position(|named| *named == action)
                    .and_then(|found| u32::try_from(found + 1).ok())
                    .map(|found| place + found),
            };
        }
        place = place
            .saturating_add(1)
            .saturating_add(u32::try_from(actions.len()).unwrap_or(u32::MAX));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shapes by callable number, as the runtime holds them.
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
            // An action with a cut, a loop with three ways, one with too
            // many to keep as a set, and calls to 1 and to itself.
            Shape {
                sites: 30,
                ways: 6,
                cuts: vec![(12, 4)],
                turns: vec![(5, 3), (8, 100)],
                calls: vec![(3, 1), (9, 1), (20, 0)],
                identity: 7,
            },
            // A function with two ways.
            Shape {
                sites: 4,
                ways: 2,
                cuts: Vec::new(),
                turns: Vec::new(),
                calls: Vec::new(),
                identity: 9,
            },
        ]
    }

    #[test]
    fn numbers_write_and_read_in_decimal() {
        for text in [
            "0",
            "7",
            "18446744073709551615",
            "18446744073709551616",
            "340282366920938463463374607431768211457",
        ] {
            let number = Number::parse(text).expect("a number");
            assert_eq!(number.decimal(), text);
        }
        for text in ["", "01", "-1", "1.5", "x"] {
            assert_eq!(Number::parse(text), None, "{text}");
        }
        let digits = [(3, 7), (0, 2), (u64::MAX - 1, u64::MAX), (1, 2)];
        let mut number = Number::from_digits(&digits);
        for (digit, radix) in digits {
            assert_eq!(number.take(radix), digit);
        }
        assert!(number.is_zero());
    }

    /// A path written from what the runtime kept reads back as the same
    /// frames, with the same key; another way, another number and key.
    #[test]
    fn a_path_reads_back_as_it_was_written() {
        let shapes = shapes();
        let mut root = Taken::new(0);
        root.stop = Stop::At(20);
        root.segments = vec![(None, 5), (Some(12), 3)];
        let mut set = Turned::default();
        set.took(2);
        set.took(0);
        set.took(2);
        let mut first = Turned::default();
        first.took(70);
        first.took(4);
        root.turns = vec![(5, set), (8, first)];
        root.calls = vec![(3, Called::Frame(1)), (20, Called::Recursive)];
        let mut child = Taken::new(1);
        child.segments = vec![(None, 1)];
        let frames = vec![root, child];
        let (path, key) = write((2, 3, "route POST /todos"), &frames, &shapes);
        let back = read(
            &Number::parse(&path).expect("decimal"),
            3,
            |at| (at == 2).then(|| ("route POST /todos".to_string(), Some(0))),
            &ByNumber(&shapes),
        )
        .expect("read back");
        assert_eq!(back.route, 2);
        assert_eq!(back.key, key);
        let root = back.root.expect("the action ran");
        assert_eq!(root.own.stop, Stop::At(20));
        assert_eq!(root.own.segments, vec![Some(5), Some(3)]);
        assert_eq!(
            root.own.turns,
            vec![Turns::Set(0b101), Turns::First(Some(70))]
        );
        assert_eq!(root.own.ran, vec![true, false, true]);
        assert_eq!(root.calls.len(), 2);
        assert_eq!(root.calls[1], (2, None));
        let (place, child) = &root.calls[0];
        assert_eq!(*place, 0);
        let child = child.as_ref().expect("a frame");
        assert_eq!(child.own.segments, vec![Some(1)]);
        assert_eq!(child.own.stop, Stop::Ran);
        // The other way through the function is another path and key.
        let mut other = frames.clone();
        other[1].segments = vec![(None, 0)];
        let (path_other, key_other) = write((2, 3, "route POST /todos"), &other, &shapes);
        assert_ne!(path_other, path);
        assert_ne!(key_other, key);
        // The same frames in a build that put the route elsewhere: another
        // number, the same key.
        let (moved, key_moved) = write((0, 5, "route POST /todos"), &frames, &shapes);
        assert_ne!(moved, path);
        assert_eq!(key_moved, key);
    }

    /// A route whose action didn't run is its place alone; a number past
    /// every path is refused.
    #[test]
    fn a_number_past_the_build_is_refused() {
        let shapes = shapes();
        let (path, _) = write((1, 3, "route GET /todos"), &[], &shapes);
        assert_eq!(path, "1");
        let route = |at: u32| Some((format!("route {at}"), Some(1)));
        let back = read(
            &Number::parse("1").expect("decimal"),
            3,
            route,
            &ByNumber(&shapes),
        )
        .expect("read");
        assert_eq!(back.root, None);
        let past = read(
            &Number::parse("99999999999").expect("decimal"),
            3,
            route,
            &ByNumber(&shapes),
        );
        assert_eq!(past, Err(Unread::TooLarge));
        let no_route = read(
            &Number::parse("2").expect("decimal"),
            3,
            |_| None,
            &ByNumber(&shapes),
        );
        assert_eq!(no_route, Err(Unread::Route));
    }
}
