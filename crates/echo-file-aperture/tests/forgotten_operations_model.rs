// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! A small model of how an aperture tells an operation it has forgotten from
//! one it has never seen (flyingrobots/echo#1765).
//!
//! It is evidence for a decision and is not merged. It enumerates every
//! delivery order of four operations from two issuers, each delivered at
//! most twice, each reply delivered or lost, with an operation abandoned, a
//! binding declared, an issuer restarted and the aperture restarted at every
//! point. It shows nothing beyond those bounds.
//!
//! `cargo test -p echo-file-aperture --test forgotten_operations_model -- --nocapture`
#![allow(clippy::expect_used, clippy::print_stdout)]

use std::collections::{BTreeMap, BTreeSet, HashSet};

/// An operation identity: who issued it, and which of theirs it is. A
/// mechanism with opaque IDs only compares it.
type Id = (u8, u8);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
enum Decision {
    Committed,
    Stale,
    Unbound,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Answer {
    Decided(Decision),
    OutcomeUnknown,
    /// Not a decision. The issuer has too many operations unacknowledged.
    WindowFull,
}

/// What a proposal asks for: a write on a basis read at revision 0 or 1, or
/// a write to a site that has no binding until one is declared.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Input {
    OnRevision(u8),
    ToUnboundSite,
}

const OPS: [(usize, Input); 4] = [
    (0, Input::OnRevision(0)),
    (0, Input::ToUnboundSite),
    (1, Input::OnRevision(0)),
    (1, Input::OnRevision(1)),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Forget {
    /// A number beyond the window retires the lowest ones.
    WhenTheWindowMoves,
    /// Only the issuer retires a number, by saying it needs none below it.
    WhenAcknowledged,
}

#[derive(Clone, Copy, Debug)]
enum Mechanism {
    /// Opaque IDs. An unremembered one is decided as new. `keep` is how many
    /// decisions are remembered, `None` for all of them.
    Opaque { keep: Option<usize>, durable: bool },
    /// Numbered operations in sessions the aperture opens.
    Sequenced {
        window: u8,
        sessions: usize,
        forget: Forget,
        /// How many retired decisions a durable history still answers for.
        history: usize,
    },
}

#[derive(Clone, PartialEq, Eq, Hash, Default)]
struct Session {
    /// Every number at or below it is retired.
    frontier: u8,
    records: BTreeMap<u8, Decision>,
}

#[derive(Clone, PartialEq, Eq, Hash, Default)]
struct Aperture {
    revision: u8,
    bound: bool,
    remembered: Vec<(Id, Decision)>,
    /// Live sessions, the least recently used first.
    live: Vec<(u8, Session)>,
    /// Every lower number was opened once. A restarted aperture must not
    /// open one again, so without storage it has to carry an incarnation.
    next_session: u8,
    history: Vec<(Id, Decision)>,
}

impl Aperture {
    fn open(&mut self, sessions: usize, history: usize) -> u8 {
        while self.live.len() >= sessions {
            let (id, session) = self.live.remove(0);
            self.retire(id, session.records, history);
        }
        let id = self.next_session;
        self.next_session += 1;
        self.live.push((id, Session::default()));
        id
    }

    fn retire(&mut self, session: u8, records: BTreeMap<u8, Decision>, history: usize) {
        for (number, decision) in records {
            self.history.push(((session, number), decision));
        }
        while self.history.len() > history {
            self.history.remove(0);
        }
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

    /// The answer, and whether the operation was evaluated for it.
    fn propose(&mut self, rule: Mechanism, id: Id, lowest: u8, input: Input) -> (Answer, bool) {
        let (window, forget, history) = match rule {
            Mechanism::Opaque { keep, .. } => {
                if let Some((_, decision)) = self.remembered.iter().find(|(known, _)| *known == id)
                {
                    return (Answer::Decided(*decision), false);
                }
                let decision = self.evaluate(input);
                self.remembered.push((id, decision));
                if keep.is_some_and(|keep| self.remembered.len() > keep) {
                    self.remembered.remove(0);
                }
                return (Answer::Decided(decision), true);
            }
            Mechanism::Sequenced {
                window,
                forget,
                history,
                ..
            } => (window, forget, history),
        };
        let (session, number) = id;
        let Some(at) = self.live.iter().position(|(live, _)| *live == session) else {
            return (self.recover(id), false);
        };
        let mut entry = self.live.remove(at);
        let retired_to = match forget {
            Forget::WhenAcknowledged => lowest.saturating_sub(1),
            Forget::WhenTheWindowMoves => number.saturating_sub(window),
        };
        entry.1.frontier = entry.1.frontier.max(retired_to);
        let kept = entry.1.records.split_off(&(entry.1.frontier + 1));
        let retired = std::mem::replace(&mut entry.1.records, kept);
        self.retire(session, retired, history);
        let answer = if number <= entry.1.frontier {
            (self.recover(id), false)
        } else if let Some(decision) = entry.1.records.get(&number) {
            (Answer::Decided(*decision), false)
        } else if number > entry.1.frontier + window {
            (Answer::WindowFull, false)
        } else {
            let decision = self.evaluate(input);
            entry.1.records.insert(number, decision);
            (Answer::Decided(decision), true)
        };
        self.live.push(entry);
        answer
    }

    fn recover(&self, id: Id) -> Answer {
        self.history
            .iter()
            .find(|(known, _)| *known == id)
            .map_or(Answer::OutcomeUnknown, |(_, decision)| {
                Answer::Decided(*decision)
            })
    }

    fn restart(&mut self, rule: Mechanism) {
        match rule {
            Mechanism::Opaque { durable, .. } => {
                if !durable {
                    self.remembered.clear();
                }
            }
            Mechanism::Sequenced { history, .. } => {
                for (id, session) in std::mem::take(&mut self.live) {
                    self.retire(id, session.records, history);
                }
            }
        }
    }

    fn retained(&self) -> usize {
        let records = self.live.iter().map(|(_, session)| session.records.len());
        self.remembered.len() + records.sum::<usize>()
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Default)]
struct World {
    aperture: Aperture,
    /// The session each issuer numbers new operations in, and the last
    /// number it used there.
    issuing: [Option<(u8, u8)>; 2],
    ids: [Option<Id>; OPS.len()],
    deliveries: [u8; OPS.len()],
    /// The issuer waits for no answer to it any more.
    done: [bool; OPS.len()],
    evaluated: [u8; OPS.len()],
    told: [BTreeSet<Decision>; OPS.len()],
    restarted: bool,
    issuer_restarted: bool,
}

/// What a search over every order found.
#[derive(Default, Debug)]
struct Found {
    states: usize,
    /// An operation was told two decisions.
    contradictions: usize,
    /// One was told `Committed` and then a refusal.
    commit_then_refusal: bool,
    /// One was told a refusal and then `Committed`.
    refusal_then_commit: bool,
    /// An operation was evaluated twice.
    evaluated_twice: usize,
    unknown: usize,
    /// `OutcomeUnknown` for an operation its issuer still waited for, with
    /// no restart to explain it.
    unknown_while_waiting: usize,
    recovered: usize,
    window_full: usize,
    /// A new operation was evaluated after another had been forgotten.
    evaluated_after_forgetting: usize,
    most_retained: usize,
}

impl World {
    /// Gives `op`, and every earlier operation of its issuer, an identity.
    fn issue(&mut self, rule: Mechanism, op: usize) {
        let issuer = OPS[op].0;
        for (earlier, (owner, _)) in OPS.iter().enumerate().take(op + 1) {
            if *owner != issuer || self.ids[earlier].is_some() {
                continue;
            }
            let (session, last) = self.issuing[issuer].unwrap_or_else(|| match rule {
                Mechanism::Opaque { .. } => {
                    self.aperture.next_session += 1;
                    (self.aperture.next_session, 0)
                }
                Mechanism::Sequenced {
                    sessions, history, ..
                } => (self.aperture.open(sessions, history), 0),
            });
            self.issuing[issuer] = Some((session, last + 1));
            self.ids[earlier] = Some((session, last + 1));
        }
    }

    /// The lowest number in `session` whose issuer still waits for it.
    fn lowest_waiting(&self, session: u8) -> u8 {
        let mine = (0..OPS.len()).filter_map(|op| Some((op, self.ids[op]?)));
        let mine = mine.filter(|(_, id)| id.0 == session).collect::<Vec<_>>();
        let waiting = mine.iter().filter(|(op, _)| !self.done[*op]);
        let after_all = mine.iter().map(|(_, id)| id.1 + 1).max().unwrap_or(1);
        waiting.map(|(_, id)| id.1).min().unwrap_or(after_all)
    }

    fn deliver(&mut self, rule: Mechanism, op: usize, reply_lost: bool, found: &mut Found) {
        self.issue(rule, op);
        self.deliveries[op] += 1;
        let id = self.ids[op].expect("issued");
        let lowest = self.lowest_waiting(id.0);
        let evaluated_before = self.evaluated.iter().filter(|times| **times > 0).count();
        let (answer, evaluated) = self.aperture.propose(rule, id, lowest, OPS[op].1);
        if evaluated {
            self.evaluated[op] += 1;
            if self.evaluated[op] > 1 {
                found.evaluated_twice += 1;
            } else if self.aperture.retained() <= evaluated_before {
                found.evaluated_after_forgetting += 1;
            }
        }
        match answer {
            Answer::Decided(decision) => {
                let new = self.told[op].insert(decision);
                if new && self.told[op].len() > 1 {
                    found.contradictions += 1;
                    if decision == Decision::Committed {
                        found.refusal_then_commit = true;
                    } else if self.told[op].contains(&Decision::Committed) {
                        found.commit_then_refusal = true;
                    }
                }
                let known = self.aperture.history.iter().any(|(known, _)| *known == id);
                found.recovered += usize::from(!evaluated && known);
            }
            Answer::OutcomeUnknown => {
                found.unknown += 1;
                let explained = self.done[op] || self.restarted || self.issuer_restarted;
                found.unknown_while_waiting += usize::from(!explained);
            }
            Answer::WindowFull => found.window_full += 1,
        }
        if !reply_lost && answer != Answer::WindowFull {
            self.done[op] = true;
        }
        found.most_retained = found.most_retained.max(self.aperture.retained());
    }

    fn successors(&self, rule: Mechanism, found: &mut Found) -> Vec<Self> {
        let mut next = Vec::new();
        for op in 0..OPS.len() {
            if self.deliveries[op] < 2 {
                for reply_lost in [false, true] {
                    let mut world = self.clone();
                    world.deliver(rule, op, reply_lost, found);
                    next.push(world);
                }
            }
        }
        // The first operation is given up without ever being delivered.
        if self.deliveries[0] == 0 && !self.done[0] {
            let mut world = self.clone();
            world.issue(rule, 0);
            world.done[0] = true;
            next.push(world);
        }
        if !self.aperture.bound {
            let mut world = self.clone();
            world.aperture.bound = true;
            next.push(world);
        }
        if !self.restarted {
            let mut world = self.clone();
            world.restarted = true;
            world.aperture.restart(rule);
            world.issuing = [None; 2];
            next.push(world);
        }
        if !self.issuer_restarted {
            let mut world = self.clone();
            world.issuer_restarted = true;
            world.issuing[0] = None;
            next.push(world);
        }
        next
    }
}

fn search(rule: Mechanism) -> Found {
    let mut found = Found::default();
    let mut seen = HashSet::from([World::default()]);
    let mut open = vec![World::default()];
    while let Some(world) = open.pop() {
        for next in world.successors(rule, &mut found) {
            if seen.insert(next.clone()) {
                open.push(next);
            }
        }
    }
    found.states = seen.len();
    println!("{rule:?}\n  {found:?}");
    found
}

const fn sequenced(forget: Forget, sessions: usize, history: usize) -> Mechanism {
    Mechanism::Sequenced {
        window: 1,
        sessions,
        forget,
        history,
    }
}

/// The check can fail: today's rule gives both contradictions of
/// flyingrobots/echo#1756.
#[test]
fn todays_rule_gives_both_contradictions() {
    let found = search(Mechanism::Opaque {
        keep: Some(1),
        durable: false,
    });
    assert!(found.commit_then_refusal && found.refusal_then_commit);
    assert!(found.evaluated_twice > 0);
}

/// A durable lookup by an opaque ID keeps the table while its history is
/// complete, and not once the history is cut.
#[test]
fn a_lookup_by_opaque_id_needs_the_whole_history() {
    let whole = search(Mechanism::Opaque {
        keep: None,
        durable: true,
    });
    assert_eq!((whole.contradictions, whole.evaluated_twice), (0, 0));
    assert_eq!(whole.most_retained, OPS.len(), "it keeps every operation");
    let cut = search(Mechanism::Opaque {
        keep: Some(1),
        durable: true,
    });
    assert!(cut.commit_then_refusal && cut.refusal_then_commit);
}

/// A sequence never contradicts itself under either rule for forgetting. A
/// window that moves by itself gives up on operations still waited for.
#[test]
fn a_sequence_with_a_frontier_never_contradicts_itself() {
    for (forget, sessions, history) in [
        (Forget::WhenTheWindowMoves, 4, 0),
        (Forget::WhenAcknowledged, 4, 0),
        (Forget::WhenAcknowledged, 1, 0),
        (Forget::WhenAcknowledged, 4, 1),
        (Forget::WhenAcknowledged, 4, OPS.len()),
    ] {
        let found = search(sequenced(forget, sessions, history));
        assert_eq!((found.contradictions, found.evaluated_twice), (0, 0));
        assert!(found.evaluated_after_forgetting > 0);
        assert!(found.most_retained <= sessions);
        let gives_up = forget == Forget::WhenTheWindowMoves || sessions == 1;
        assert_eq!(found.unknown_while_waiting > 0, gives_up);
        assert_eq!(found.recovered > 0, history > 0);
    }
}
