// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Rebuild private runtime views only from verified committed Actions.
use super::{
    digest, Command, Conflict, Error, Fence, Genesis, Hash, Plan, Realm, Terminal, Tick,
    TrustedRuntimeHost,
};
use crate::{
    echo_operation_action_envelope_v1, EchoOperationActionOutcomeV1, EchoOperationEffectArmV1,
    EchoOperationInvocation, EngineBuilder, InboxPolicy, IngressTarget, PlaybackMode,
    WorldlineRuntime, WriterHead,
};
use echo_edict_canonical::{
    decode_canonical_cbor_v1, encode_canonical_cbor_v1, CanonicalValueV1 as Value,
};

fn evidence<E>(_: E) -> Error {
    Error::Evidence
}
impl Genesis {
    pub(super) fn identity(&self) -> Hash {
        digest(
            b"genesis",
            &[
                &self.realm,
                self.head.worldline_id.as_bytes(),
                self.head.head_id.as_bytes(),
                &self.state.state_root(),
                &crate::tick_patch::realm_graph_digest(self.state.warp_state(), self.state.root()),
                &self.admission.identity(),
                &self.candidate.admission_policy_identity(),
                &self.candidate.package_identity(),
                &self.resolver.admission_policy_identity(),
                &self.resolver.package_identity(),
            ],
        )
    }
    pub(super) fn host(&self) -> Result<TrustedRuntimeHost, Error> {
        if !self.candidate.admission_policy().is_sequence()
            || self.resolver.admission_policy().is_sequence()
            || self
                .resolver
                .package()
                .program()
                .as_effect_program()
                .and_then(|p| p.effect_profile())
                .is_none()
            || self.candidate.package().authority_profile_identity()
                != self.resolver.package().authority_profile_identity()
        {
            return Err(Error::Evidence);
        }
        let root = self.state.root();
        let store = self
            .state
            .store(&root.warp_id)
            .ok_or(Error::Evidence)?
            .clone();
        let mut runtime = WorldlineRuntime::new();
        runtime
            .register_worldline(self.head.worldline_id, self.state.clone())
            .map_err(evidence)?;
        runtime
            .register_writer_head(WriterHead::with_routing(
                self.head,
                PlaybackMode::Play,
                InboxPolicy::AcceptAll,
                None,
                true,
            ))
            .map_err(evidence)?;
        let engine = EngineBuilder::new(store, root.local_id).build();
        let mut host = TrustedRuntimeHost::new(runtime, engine).map_err(evidence)?;
        host.install_echo_operation_action_admission_policy_v1(self.admission);
        for pin in [&self.candidate, &self.resolver] {
            host.install_admitted_echo_operation_package(pin.clone())
                .map_err(evidence)?;
        }
        Ok(host)
    }
    fn execute(
        &self,
        host: &mut TrustedRuntimeHost,
        bytes: &[u8],
    ) -> Result<(Hash, Hash, Hash), Error> {
        let env = echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: self.head },
            bytes.to_vec(),
        )
        .map_err(evidence)?;
        let id = host
            .app()
            .submit_intent(env)
            .map_err(evidence)?
            .submission_id;
        host.tick_once().map_err(|_| Error::Refused)?;
        let Some(EchoOperationActionOutcomeV1::Effect(result)) =
            host.echo_operation_action_outcome_v1(&id)
        else {
            return Err(Error::Refused);
        };
        let EchoOperationEffectArmV1::Committed {
            patch_digest,
            footprint_digest,
            observation_digest,
        } = result.arm()
        else {
            return Err(Error::Refused);
        };
        Ok((*patch_digest, *footprint_digest, *observation_digest))
    }
}

fn input(inv: &EchoOperationInvocation) -> Result<&[u8], Error> {
    inv.application_input_bytes().ok_or(Error::Evidence)
}
fn reanchor(bytes: &[u8], anchor: Hash) -> Result<Vec<u8>, Error> {
    let mut value = decode_canonical_cbor_v1(bytes).map_err(evidence)?;
    let Value::Map(fields) = &mut value else {
        return Err(Error::Evidence);
    };
    let (_, v) = fields
        .iter_mut()
        .find(|(key, _)| matches!(key,Value::Text(s) if s=="anchor"))
        .ok_or(Error::Evidence)?;
    *v = Value::Bytes(anchor.to_vec());
    encode_canonical_cbor_v1(&value).map_err(evidence)
}

impl Realm {
    /// Recover the canonical resolver input from a retained rejection.
    /// # Errors
    /// Refuses an unknown outcome, an unavailable log or invalid evidence.
    pub fn resolver_input(&self, outcome: Hash) -> Result<Vec<u8>, Error> {
        self.wal.check()?;
        let (_, original) = self.conflicts.get(&outcome).ok_or(Error::Unavailable)?;
        let source = EchoOperationInvocation::from_canonical_bytes(original).map_err(evidence)?;
        reanchor(input(&source)?, outcome)
    }
    fn check(&self, fence: Fence) -> Result<(), Error> {
        if self.fence != fence {
            return Err(Error::Fenced);
        }
        self.wal.check()
    }
    pub(super) fn proposal(&self, command: &Command) -> Result<Tick, Error> {
        let Command::Propose {
            fence,
            attempt,
            at,
            bytes,
        } = command
        else {
            return Err(Error::Evidence);
        };
        self.check(*fence)?;
        if self.terminals.contains_key(attempt)
            || self.conflicts.values().any(|(c, _)| c.attempt == *attempt)
        {
            return Err(Error::Unavailable);
        }
        let inv = EchoOperationInvocation::from_canonical_bytes(bytes).map_err(evidence)?;
        if inv.package_id().as_hash() != self.genesis.candidate.package_identity()
            || reanchor(input(&inv)?, fence.anchor(*attempt))? != input(&inv)?
        {
            return Err(Error::Evidence);
        }
        self.evaluate(*at, bytes, &inv)
    }

    fn evaluate(
        &self,
        at: usize,
        bytes: &[u8],
        inv: &EchoOperationInvocation,
    ) -> Result<Tick, Error> {
        let mut host = self.genesis.host()?;
        for action in self.actions.get(..at).ok_or(Error::Evidence)? {
            self.genesis.execute(&mut host, action)?;
        }
        let basis = inv.evaluation_basis();
        let parent = |h: &TrustedRuntimeHost| {
            h.echo_operation_evaluation_basis_v1(self.genesis.head, basis.application_basis())
                .map_err(evidence)
        };
        if parent(&host)? != basis {
            return Err(Error::Evidence);
        }
        let expected = basis.identity().as_hash();
        let current = parent(&self.host)?.identity().as_hash();
        let (patch, footprint, observation) = self.genesis.execute(&mut host, bytes)?;
        let read_set = digest(b"read-set", &[&expected, &footprint]);
        let identity = digest(
            b"candidate",
            &[
                &self.genesis.identity(),
                bytes,
                &read_set,
                &patch,
                &observation,
                &parent(&host)?.identity().as_hash(),
            ],
        );
        Ok(Tick {
            host,
            expected,
            current,
            identity,
            read_set,
            observation,
        })
    }

    fn plan(&self, cmd: &Command, order: u64, prepared: Option<Hash>) -> Result<Plan, Error> {
        let (attempt, tick) = match cmd {
            Command::Transfer(fence) => {
                self.check(*fence)?;
                return Ok(Plan::Transfer(Fence {
                    epoch: fence.epoch.checked_add(1).ok_or(Error::Fenced)?,
                    ..*fence
                }));
            }
            Command::Propose { attempt, fence, .. } => {
                let tick = self.proposal(cmd)?;
                if prepared.is_some_and(|id| id != tick.identity) {
                    return Err(Error::Evidence);
                }
                if tick.expected != tick.current {
                    let outcome = digest(
                        b"read-set-changed",
                        &[
                            &self.prefix,
                            &order.to_be_bytes(),
                            &tick.identity,
                            &tick.current,
                        ],
                    );
                    return Ok(Plan::Reject(Box::new(Conflict {
                        attempt: *attempt,
                        fence: *fence,
                        order,
                        candidate: tick.identity,
                        read_set: tick.read_set,
                        expected: tick.expected,
                        current: tick.current,
                        outcome,
                    })));
                }
                (*attempt, tick)
            }
            Command::Resolve {
                fence,
                outcome,
                bytes,
            } => {
                self.check(*fence)?;
                let (c, _) = self.conflicts.get(outcome).ok_or(Error::Unavailable)?;
                if self.terminals.contains_key(&c.attempt) {
                    return Err(Error::Unavailable);
                }
                let inv = EchoOperationInvocation::from_canonical_bytes(bytes).map_err(evidence)?;
                if inv.package_id().as_hash() != self.genesis.resolver.package_identity()
                    || input(&inv)? != self.resolver_input(*outcome)?
                {
                    return Err(Error::Evidence);
                }
                (c.attempt, self.evaluate(self.position(), bytes, &inv)?)
            }
        };
        let terminal = Terminal {
            attempt,
            order,
            observation: tick.observation,
            identity: digest(
                b"terminal",
                &[&self.prefix, &order.to_be_bytes(), &attempt, &tick.identity],
            ),
        };
        Ok(Plan::Publish(Box::new(tick), terminal))
    }

    pub(super) fn apply(
        &mut self,
        cmd: Command,
        recorded: Option<Hash>,
        prepared: Option<Hash>,
    ) -> Result<Plan, Error> {
        let order = self.order.checked_add(1).ok_or(Error::Evidence)?;
        let mut plan = self.plan(&cmd, order, prepared)?;
        let result = match &plan {
            Plan::Publish(_, t) => t.identity,
            Plan::Reject(c) => c.outcome,
            Plan::Transfer(f) => f.anchor(self.prefix),
        };
        let record = cmd.encode()?;
        let stamp = digest(b"record", &[&self.prefix, &record, &result]);
        if let Some(expected) = recorded {
            if expected != stamp {
                return Err(Error::Evidence);
            }
        } else {
            self.wal.publish(&record, stamp)?;
        }
        self.order = order;
        self.prefix = stamp;
        match &mut plan {
            Plan::Publish(tick, t) => {
                std::mem::swap(&mut self.host, &mut tick.host);
                self.actions.push(cmd.into_bytes());
                self.terminals.insert(t.attempt, *t);
            }
            Plan::Reject(c) => {
                self.conflicts.insert(c.outcome, (**c, cmd.into_bytes()));
            }
            Plan::Transfer(f) => self.fence = *f,
        }
        Ok(plan)
    }
}
