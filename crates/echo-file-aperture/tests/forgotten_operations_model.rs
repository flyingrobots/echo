// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! A model of how an aperture tells an operation it has forgotten from one
//! it has never seen (flyingrobots/echo#1765).
//!
//! It is evidence for a decision and is not merged. For each set of rules it
//! enumerates every reachable state, and it shows nothing beyond its bounds.
//!
//! - A request that was sent may arrive at any later time, in any order, any
//!   number of times, or never. It carries the acknowledgement its issuer
//!   could give when it was sent. An answer may be lost.
//! - An issuer writes down an operation's identity before it sends it, and
//!   an answer before it acknowledges it. It may crash between any two steps
//!   and then has only what it wrote down.
//! - The aperture commits a decision with its record and its frontier in one
//!   step. Otherwise it retires records in memory, makes the frontier
//!   durable, and drops the durable records, in separate steps. It may crash
//!   between any two.
//!
//! `cargo test --release -p echo-file-aperture --test forgotten_operations_model -- --nocapture --test-threads=1`
#![allow(clippy::expect_used, clippy::print_stdout)]

use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A session and a number in it, counted from one.
type Id = (u8, u8);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
enum Decision {
    Committed,
    Stale,
    Unbound,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
enum Answer {
    Decided(Decision),
    OutcomeUnknown,
}

/// A write on a basis read at a revision, or a write to a site that has no
/// binding until one is declared.
#[derive(Clone, Copy, Debug)]
enum Input {
    OnRevision(u8),
    ToUnboundSite,
}

/// Each operation: its issuer and what it asks for.
type Ops = &'static [(usize, Input)];

/// Three operations of one issuer. The last needs the revision that the
/// first makes, so the order they are decided in shows.
const ONE_ISSUER: Ops = &[
    (0, Input::OnRevision(0)),
    (0, Input::ToUnboundSite),
    (0, Input::OnRevision(1)),
];

/// Four operations of one issuer. The first and the second race for one
/// revision.
const LONGER: Ops = &[
    (0, Input::OnRevision(0)),
    (0, Input::OnRevision(0)),
    (0, Input::ToUnboundSite),
    (0, Input::OnRevision(1)),
];

/// Two operations of one issuer and one of another, for the same revision.
const TWO_ISSUERS: Ops = &[
    (0, Input::OnRevision(0)),
    (0, Input::ToUnboundSite),
    (1, Input::OnRevision(0)),
];

const ISSUERS: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(clippy::struct_excessive_bools)]
struct Rules {
    window: u8,
    sessions: usize,
    /// The aperture has storage.
    durable: bool,
    crashes: u8,
    /// Today's rule instead of a sequence: remember this many decisions and
    /// decide everything else as new.
    todays_rule: Option<usize>,
    /// Each of these breaks one rule.
    evicts_a_session_when_full: bool,
    keeps_a_session_nobody_confirmed: bool,
    closes_before_the_close_is_durable: bool,
    decides_without_writing_the_frontier: bool,
    drops_records_before_the_frontier_is_durable: bool,
    forgets_which_sessions_it_opened: bool,
    acknowledges_before_writing_down: bool,
    acknowledges_past_an_unresolved_operation: bool,
    /// The aperture passes a number it has no record of when told to.
    retires_what_it_never_decided: bool,
}

const RULES: Rules = Rules {
    window: 2,
    sessions: 2,
    durable: true,
    crashes: 1,
    todays_rule: None,
    evicts_a_session_when_full: false,
    keeps_a_session_nobody_confirmed: false,
    closes_before_the_close_is_durable: false,
    decides_without_writing_the_frontier: false,
    drops_records_before_the_frontier_is_durable: false,
    forgets_which_sessions_it_opened: false,
    acknowledges_before_writing_down: false,
    acknowledges_past_an_unresolved_operation: false,
    retires_what_it_never_decided: false,
};

#[derive(Clone, PartialEq, Eq, Hash, Default)]
struct Session {
    /// Its issuer has said that it wrote the session down. Until then no
    /// operation is sent in it, and it can be given up without loss.
    confirmed: bool,
    /// Every number at or below it is retired.
    frontier: u8,
    records: BTreeMap<u8, Decision>,
}

#[derive(Clone, PartialEq, Eq, Hash, Default)]
struct Sessions {
    live: BTreeMap<u8, Session>,
    /// Every lower number was issued once.
    next: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
struct Operation {
    /// Written down before it is sent.
    id: Option<Id>,
    /// Heard, and lost in a crash.
    heard: Option<Answer>,
    /// Written down.
    resolved: Option<Answer>,
    evaluated: bool,
    told: Option<Decision>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct World {
    revision: u8,
    bound: bool,
    memory: Sessions,
    disk: Sessions,
    /// For today's rule, the oldest first.
    remembered: Vec<(Id, Decision)>,
    ops: Vec<Operation>,
    /// The session each issuer has written down.
    issuing: [Option<u8>; ISSUERS],
    confirmed: [bool; ISSUERS],
    closed: [bool; ISSUERS],
    /// The answer to one request to open a session was lost.
    open_was_lost: bool,
    /// Requests that were sent, one bit for each operation and
    /// acknowledgement.
    sent: u64,
    aperture_crashes: u8,
    issuer_crashes: u8,
}

/// What the search over every reachable state found.
#[derive(Default, Debug)]
struct Found {
    states: usize,
    /// An operation was told two different decisions.
    contradicted: bool,
    evaluated_twice: bool,
    /// `OutcomeUnknown` for an operation whose issuer has no answer yet.
    unknown_while_unresolved: bool,
    /// `OutcomeUnknown` for a request that arrived late, whose issuer has
    /// its answer.
    unknown_when_resolved: bool,
    recovered_from_disk: bool,
    /// A later number was decided while an earlier one was not.
    out_of_order: bool,
    window_full: bool,
    open_refused: bool,
    most_sessions: usize,
    decided_after_retiring: bool,
    /// The most records of one session, and of all, held in memory.
    most_in_a_session: usize,
    most_in_memory: usize,
    /// States from which no sequence of steps resolves every operation.
    stuck: usize,
}

const fn message(op: usize, acknowledged: u8) -> u64 {
    1 << (op * 8 + acknowledged as usize)
}

impl World {
    fn new(ops: Ops) -> Self {
        Self {
            revision: 0,
            bound: false,
            memory: Sessions::default(),
            disk: Sessions::default(),
            remembered: Vec::new(),
            ops: vec![Operation::default(); ops.len()],
            issuing: [None; ISSUERS],
            confirmed: [false; ISSUERS],
            closed: [false; ISSUERS],
            open_was_lost: false,
            sent: 0,
            aperture_crashes: 0,
            issuer_crashes: 0,
        }
    }

    /// Numbers the sessions anything still refers to from zero. A session is
    /// only ever compared with another, so worlds that differ in the
    /// numbers alone are one. Without this, issuers that take each other's
    /// place for ever would make the search endless.
    fn renumber(&mut self) {
        let held = self.memory.live.keys().chain(self.disk.live.keys());
        let written = self.issuing.iter().flatten();
        let used = self.ops.iter().filter_map(|op| op.id.as_ref());
        let known = held.chain(written).chain(used.map(|id| &id.0));
        let known = known.copied().collect::<BTreeSet<_>>();
        let new = |old: u8| {
            let at = known.iter().position(|session| *session == old);
            u8::try_from(at.expect("it is known")).expect("few sessions")
        };
        for sessions in [&mut self.memory, &mut self.disk] {
            let live = std::mem::take(&mut sessions.live);
            sessions.live = live.into_iter().map(|(id, live)| (new(id), live)).collect();
            sessions.next = u8::try_from(known.len()).expect("few sessions");
        }
        for session in self.issuing.iter_mut().flatten() {
            *session = new(*session);
        }
        for id in self.ops.iter_mut().filter_map(|op| op.id.as_mut()) {
            id.0 = new(id.0);
        }
    }

    fn resolved(&self) -> bool {
        self.ops.iter().all(|op| op.resolved.is_some())
    }

    fn evaluate(&mut self, input: Input) -> Decision {
        match input {
            Input::ToUnboundSite if self.bound => Decision::Committed,
            Input::ToUnboundSite => Decision::Unbound,
            Input::OnRevision(basis) if basis == self.revision => {
                self.revision += 1;
                Decision::Committed
            }
            Input::OnRevision(_) => Decision::Stale,
        }
    }

    /// Opens a session, or refuses when every one is taken. One that was
    /// never confirmed gives way.
    fn open(&mut self, rules: Rules) -> Option<u8> {
        if self.memory.live.len() >= rules.sessions {
            let gives_way = |session: &Session| {
                rules.evicts_a_session_when_full
                    || !session.confirmed && !rules.keeps_a_session_nobody_confirmed
            };
            let mut live = self.memory.live.iter();
            let (id, _) = live.find(|(_, session)| gives_way(session))?;
            let id = *id;
            self.memory.live.remove(&id);
            self.disk.live.remove(&id);
        }
        let session = self.memory.next;
        self.memory.next += 1;
        self.memory.live.insert(session, Session::default());
        self.disk.live.insert(session, Session::default());
        if !rules.forgets_which_sessions_it_opened {
            self.disk.next = self.memory.next;
        }
        Some(session)
    }

    /// The highest number everything below which the issuer is finished with.
    fn acknowledgement(&self, rules: Rules, session: u8) -> u8 {
        let mine = self
            .ops
            .iter()
            .filter_map(|op| op.id.filter(|id| id.0 == session).map(|id| (id.1, op)));
        let finished = |op: &Operation| {
            op.resolved.is_some() || rules.acknowledges_before_writing_down && op.heard.is_some()
        };
        if rules.acknowledges_past_an_unresolved_operation {
            let finished = mine.filter(|(_, op)| finished(op));
            return finished.map(|(number, _)| number).max().unwrap_or(0);
        }
        let mine = mine.collect::<BTreeMap<_, _>>();
        let finished = mine.iter().take_while(|(_, op)| finished(op));
        finished.map(|(number, _)| *number).last().unwrap_or(0)
    }

    /// Answers a request, or `None` when the window is full.
    fn propose(
        &mut self,
        rules: Rules,
        ops: Ops,
        op: usize,
        acknowledged: u8,
        found: &mut Found,
    ) -> Option<Answer> {
        let id @ (session, number) = self.ops[op].id.expect("it was sent");
        if let Some(keep) = rules.todays_rule {
            if let Some((_, decision)) = self.remembered.iter().find(|(known, _)| *known == id) {
                return Some(Answer::Decided(*decision));
            }
            let decision = self.evaluate(ops[op].1);
            self.note_evaluation(op, found);
            self.remembered.push((id, decision));
            if self.remembered.len() > keep {
                self.remembered.remove(0);
            }
            return Some(Answer::Decided(decision));
        }
        if let Some(live) = self.memory.live.get_mut(&session) {
            while live.frontier < acknowledged
                && (rules.retires_what_it_never_decided
                    || live.records.contains_key(&(live.frontier + 1)))
            {
                live.frontier += 1;
                live.records.remove(&live.frontier);
            }
            if let Some(decision) = live.records.get(&number) {
                return Some(Answer::Decided(*decision));
            }
            if number > live.frontier + rules.window {
                found.window_full = true;
                return None;
            }
            if number > live.frontier {
                found.decided_after_retiring |= live.frontier > 0;
                found.out_of_order |=
                    live.frontier + 1 < number && !live.records.contains_key(&(live.frontier + 1));
                let decision = self.evaluate(ops[op].1);
                self.note_evaluation(op, found);
                if !rules.decides_without_writing_the_frontier {
                    let frontier = self.memory.live[&session].frontier;
                    if let Some(live) = self.disk.live.get_mut(&session) {
                        live.frontier = frontier;
                    }
                }
                for sessions in [&mut self.memory, &mut self.disk] {
                    if let Some(live) = sessions.live.get_mut(&session) {
                        live.records.insert(number, decision);
                    }
                }
                let held = |live: &Session| live.records.len();
                let sizes = || self.memory.live.values().map(held);
                found.most_in_a_session = found.most_in_a_session.max(sizes().max().unwrap_or(0));
                found.most_in_memory = found.most_in_memory.max(sizes().sum());
                return Some(Answer::Decided(decision));
            }
        }
        // It may have been decided, and memory has nothing on it.
        let on_disk = self.disk.live.get(&session);
        let decision = on_disk.and_then(|session| session.records.get(&number));
        if let Some(decision) = decision.filter(|_| rules.durable) {
            found.recovered_from_disk = true;
            return Some(Answer::Decided(*decision));
        }
        if self.ops[op].resolved.is_some() {
            found.unknown_when_resolved = true;
        } else {
            found.unknown_while_unresolved = true;
        }
        Some(Answer::OutcomeUnknown)
    }

    fn note_evaluation(&mut self, op: usize, found: &mut Found) {
        found.evaluated_twice |= self.ops[op].evaluated;
        self.ops[op].evaluated = true;
    }

    fn crash_aperture(&mut self, rules: Rules) {
        self.aperture_crashes += 1;
        if rules.durable {
            self.memory = self.disk.clone();
            for session in self.memory.live.values_mut() {
                session.records = session.records.split_off(&(session.frontier + 1));
            }
        } else {
            // Nothing is left. It has to know which sessions it must not
            // open again all the same.
            self.memory.live.clear();
            self.disk = self.memory.clone();
            self.remembered.clear();
        }
    }

    fn successors(&self, rules: Rules, ops: Ops, found: &mut Found) -> Vec<Self> {
        let mut next = Vec::new();
        let mut step = |change: &mut dyn FnMut(&mut Self)| {
            let mut world = self.clone();
            change(&mut world);
            world.renumber();
            next.push(world);
        };
        for issuer in 0..ISSUERS {
            let mine = |op: &usize| ops[*op].0 == issuer;
            if !(0..ops.len()).any(|op| mine(&op)) || self.closed[issuer] {
                continue;
            }
            let Some(session) = self.issuing[issuer] else {
                step(&mut |world| {
                    world.issuing[issuer] = world.open(rules);
                    found.open_refused |= world.issuing[issuer].is_none();
                    found.most_sessions = found.most_sessions.max(world.memory.live.len());
                });
                if !self.open_was_lost {
                    step(&mut |world| {
                        world.open(rules);
                        world.open_was_lost = true;
                    });
                }
                continue;
            };
            if !self.confirmed[issuer] {
                step(&mut |world| {
                    for sessions in [&mut world.memory, &mut world.disk] {
                        match sessions.live.get_mut(&session) {
                            Some(live) => {
                                live.confirmed = true;
                                world.confirmed[issuer] = true;
                            }
                            // It gave way. Nothing was sent in it.
                            None => world.issuing[issuer] = None,
                        }
                    }
                });
                continue;
            }
            // It writes down the identity of its next operation.
            if let Some(op) = (0..ops.len())
                .filter(mine)
                .find(|op| self.ops[*op].id.is_none())
            {
                let numbered = |op: &&Operation| op.id.is_some_and(|id| id.0 == session);
                let last = self.ops.iter().filter(numbered).count();
                let number = u8::try_from(last + 1).expect("few operations");
                step(&mut |world| world.ops[op].id = Some((session, number)));
            }
            // It has every answer and closes the session.
            if (0..ops.len())
                .filter(mine)
                .all(|op| self.ops[op].resolved.is_some())
            {
                step(&mut |world| {
                    world.closed[issuer] = true;
                    world.memory.live.remove(&session);
                    if !rules.closes_before_the_close_is_durable {
                        world.disk.live.remove(&session);
                    }
                });
            }
        }
        for (op, state) in self.ops.iter().enumerate() {
            // It sends an operation it has no answer to.
            if let Some(id) = state.id.filter(|_| state.resolved.is_none()) {
                let acknowledged = self.acknowledgement(rules, id.0);
                step(&mut |world| world.sent |= message(op, acknowledged));
            }
            if state.heard.is_some() && state.resolved.is_none() {
                step(&mut |world| world.ops[op].resolved = world.ops[op].heard);
            }
            for acknowledged in 0..8 {
                if self.sent & message(op, acknowledged) == 0 {
                    continue;
                }
                for lost in [false, true] {
                    step(&mut |world| {
                        let answer = world.propose(rules, ops, op, acknowledged, found);
                        if let Some(Answer::Decided(decision)) = answer {
                            let before = world.ops[op].told.replace(decision);
                            found.contradicted |= before.is_some_and(|told| told != decision);
                        }
                        if !lost && world.ops[op].resolved.is_none() {
                            world.ops[op].heard = answer.or(world.ops[op].heard);
                        }
                    });
                }
            }
        }
        if !self.bound {
            step(&mut |world| world.bound = true);
        }
        if rules.durable && self.memory != self.disk {
            step(&mut |world| {
                // The frontiers, and which sessions were closed.
                let live = &world.memory.live;
                world.disk.live.retain(|id, _| live.contains_key(id));
                for (id, session) in &mut world.disk.live {
                    session.frontier = live[id].frontier;
                }
            });
            step(&mut |world| {
                for (id, session) in &mut world.disk.live {
                    let durable = session.frontier;
                    let memory = world.memory.live.get(id).map_or(durable, |s| s.frontier);
                    let early = rules.drops_records_before_the_frontier_is_durable;
                    let to = if early { memory } else { durable };
                    session.records.retain(|number, _| *number > to);
                }
            });
        }
        if self.aperture_crashes < rules.crashes {
            step(&mut |world| {
                world.crash_aperture(rules);
                found.most_sessions = found.most_sessions.max(world.memory.live.len());
            });
        }
        if self.issuer_crashes < rules.crashes {
            step(&mut |world| {
                world.issuer_crashes += 1;
                for op in &mut world.ops {
                    op.heard = None;
                }
            });
        }
        next
    }
}

/// Searches every state, or until `enough` has been found.
fn search(name: &str, rules: Rules, ops: Ops, enough: fn(&Found) -> bool) -> Found {
    let mut found = Found::default();
    let mut index = HashMap::from([(World::new(ops), 0_usize)]);
    let mut open = vec![(World::new(ops), 0_usize)];
    // Who leads to each state, to find the states that lead nowhere.
    let mut from: Vec<Vec<u32>> = vec![Vec::new()];
    let mut done = BTreeSet::new();
    while let Some((world, at)) = open.pop() {
        if enough(&found) {
            found.states = index.len();
            println!("{name}, stopped early\n  {found:?}");
            return found;
        }
        if world.resolved() {
            done.insert(at);
        }
        let source = u32::try_from(at).expect("a small model");
        for next in world.successors(rules, ops, &mut found) {
            let new = index.len();
            let to = *index.entry(next.clone()).or_insert(new);
            if to == new {
                from.push(Vec::new());
                open.push((next, new));
            }
            from[to].push(source);
        }
    }
    found.states = index.len();
    drop(index);
    let mut reaches = vec![false; from.len()];
    let mut open = done.into_iter().collect::<Vec<_>>();
    while let Some(at) = open.pop() {
        if !std::mem::replace(&mut reaches[at], true) {
            open.extend(from[at].iter().map(|source| *source as usize));
        }
    }
    found.stuck = reaches.iter().filter(|reaches| !**reaches).count();
    println!("{name}\n  {found:?}");
    found
}

/// What holds under the rules the owner adopted, whatever is lost.
fn assert_kept(found: &Found, rules: Rules) {
    assert!(!found.contradicted);
    assert!(!found.evaluated_twice);
    assert_eq!(found.stuck, 0, "every operation can still be resolved");
    assert!(found.decided_after_retiring);
    assert!(found.most_in_a_session <= rules.window as usize);
    assert!(found.most_in_memory <= rules.window as usize * rules.sessions);
    assert!(found.most_sessions <= rules.sessions);
}

/// For a search of every state.
const fn never(_: &Found) -> bool {
    false
}

#[test]
fn several_operations_wait_in_one_session_and_finish_in_any_order() {
    let found = search("one issuer, durable", RULES, ONE_ISSUER, never);
    assert_kept(&found, RULES);
    assert!(!found.unknown_while_unresolved);
    assert!(found.out_of_order && found.window_full && found.recovered_from_disk);
}

#[test]
fn a_full_aperture_refuses_a_session_and_keeps_the_ones_it_has() {
    let rules = Rules {
        sessions: 1,
        ..RULES
    };
    let found = search("two issuers, one session", rules, TWO_ISSUERS, never);
    assert_kept(&found, rules);
    assert!(!found.unknown_while_unresolved);
    assert!(found.open_refused);
}

#[test]
fn an_aperture_without_storage_is_only_uncertain_after_a_crash() {
    let rules = Rules {
        durable: false,
        ..RULES
    };
    let found = search("one issuer, no storage", rules, ONE_ISSUER, never);
    assert_kept(&found, rules);
    assert!(found.unknown_while_unresolved);
    let calm = Rules {
        crashes: 0,
        ..rules
    };
    let found = search("one issuer, no storage, no crash", calm, ONE_ISSUER, never);
    assert_kept(&found, calm);
    assert!(!found.unknown_while_unresolved);
}

/// The checks can fail. Each of these breaks one rule.
#[test]
fn every_rule_is_needed() {
    let today = Rules {
        todays_rule: Some(1),
        crashes: 0,
        ..RULES
    };
    let found = search("today's rule", today, TWO_ISSUERS, |found| {
        found.contradicted
    });
    assert!(found.contradicted && found.evaluated_twice);

    let early = Rules {
        drops_records_before_the_frontier_is_durable: true,
        ..RULES
    };
    let found = search("records dropped too early", early, ONE_ISSUER, |found| {
        found.evaluated_twice
    });
    assert!(found.evaluated_twice);

    let narrow = Rules {
        decides_without_writing_the_frontier: true,
        ..RULES
    };
    let found = search("a frontier not written", narrow, ONE_ISSUER, |found| {
        found.most_in_a_session > RULES.window as usize
    });
    assert!(found.most_in_a_session > RULES.window as usize);

    let evicts = Rules {
        sessions: 1,
        evicts_a_session_when_full: true,
        crashes: 0,
        durable: false,
        ..RULES
    };
    let found = search("a session evicted", evicts, TWO_ISSUERS, |found| {
        found.unknown_while_unresolved
    });
    assert!(found.unknown_while_unresolved && !found.evaluated_twice);

    let hasty = Rules {
        acknowledges_before_writing_down: true,
        ..RULES
    };
    let found = search(
        "acknowledged before written down",
        hasty,
        ONE_ISSUER,
        |found| found.unknown_while_unresolved,
    );
    assert!(found.unknown_while_unresolved && !found.evaluated_twice);

    let skips = Rules {
        acknowledges_past_an_unresolved_operation: true,
        retires_what_it_never_decided: true,
        crashes: 0,
        ..RULES
    };
    let found = search(
        "acknowledged past an unresolved one",
        skips,
        ONE_ISSUER,
        |found| found.unknown_while_unresolved,
    );
    assert!(found.unknown_while_unresolved && !found.evaluated_twice);
}

/// A close that is not durable brings the session back after a crash, and
/// its issuer has gone. So does a session whose issuer never heard of it.
#[test]
fn a_session_nobody_holds_does_not_keep_its_place() {
    let forgets = Rules {
        sessions: 1,
        closes_before_the_close_is_durable: true,
        ..RULES
    };
    let found = search("a close not durable", forgets, TWO_ISSUERS, never);
    assert!(found.stuck > 0 && found.most_sessions > forgets.sessions);
    let orphans = Rules {
        sessions: 1,
        keeps_a_session_nobody_confirmed: true,
        ..RULES
    };
    let found = search("an open nobody heard", orphans, TWO_ISSUERS, never);
    assert!(found.stuck > 0);
}

/// A longer run of operations, and a wider window, without a crash.
#[test]
fn a_longer_sequence_behaves_the_same() {
    for window in [2, 3] {
        let rules = Rules {
            window,
            crashes: 0,
            ..RULES
        };
        let found = search("four operations, no crash", rules, LONGER, never);
        assert_kept(&found, rules);
        assert!(!found.unknown_while_unresolved && found.out_of_order);
    }
}

/// A session identity that is issued twice gives one operation the answer
/// of another. Nothing in the aperture can notice.
#[test]
fn a_session_issued_twice_answers_for_the_wrong_operation() {
    let mut world = World::new(TWO_ISSUERS);
    let mut found = Found::default();
    let rules = Rules {
        forgets_which_sessions_it_opened: true,
        ..RULES
    };
    let first = world.open(rules).expect("open");
    world.memory.live.remove(&first);
    world.disk.live.remove(&first);
    world.crash_aperture(rules);
    let second = world.open(rules).expect("open");
    assert_eq!(first, second);
    world.ops[0].id = Some((first, 1));
    world.ops[2].id = Some((second, 1));
    let one = world.propose(rules, TWO_ISSUERS, 0, 0, &mut found);
    let other = world.propose(rules, TWO_ISSUERS, 2, 0, &mut found);
    assert_eq!(one, Some(Answer::Decided(Decision::Committed)));
    assert_eq!(other, one, "it should have been stale");
}
