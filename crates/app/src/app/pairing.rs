use std::net::{IpAddr, SocketAddr};

use openremote_auth::Fingerprint;
use openremote_proto::{ui, wire};
use openremote_viewer::{ProbeOutcome, Problem};

use super::node::Reach;
use super::{Action, App};
use crate::discovery::{PORT, tailscale_address};
use crate::pairing::{PairingLink, machine_name, parse_link};
use crate::problem::{self, Kind};
use crate::remedy::{self, Subject, intent};

#[derive(Debug)]
pub(super) struct Attempt {
    id: u64,
    retry: ui::intent::Intent,
    name: String,
    link: Option<PairingLink>,
    stage: Stage,
}

#[derive(Debug)]
enum Stage {
    Resolving,
    Probing(IpAddr),
    Failed { kind: Kind, node: Option<String> },
}

type Refusal = (Kind, Option<String>);

fn refused(kind: Kind) -> Refusal {
    (kind, None)
}

impl App {
    pub(super) fn pair(&mut self, text: String, out: &mut Vec<Action>) {
        if self.env.local_api {
            return;
        }
        let id = self.take_id();
        let parsed = parse_link(&text);
        let retry = ui::intent::Intent::Pair(text);
        self.pairing = Some(match parsed {
            Ok(link) => {
                out.push(Action::PairProbe {
                    attempt: id,
                    address: SocketAddr::new(link.address, PORT),
                    pin: Some(link.key),
                });
                Attempt {
                    id,
                    retry,
                    name: link.name.clone(),
                    stage: Stage::Probing(link.address),
                    link: Some(link),
                }
            }
            Err(_) => Attempt {
                id,
                retry,
                name: String::new(),
                link: None,
                stage: Stage::Failed {
                    kind: Kind::PairingCodeInvalid(()),
                    node: None,
                },
            },
        });
    }

    pub(super) fn add_by_name(&mut self, text: &str, out: &mut Vec<Action>) {
        if self.env.local_api {
            return;
        }
        let id = self.take_id();
        let (name, stage) = match machine_name(text) {
            Some(name) => {
                out.push(Action::Resolve {
                    attempt: id,
                    name: name.clone(),
                });
                (name, Stage::Resolving)
            }
            None => (
                text.trim().to_owned(),
                Stage::Failed {
                    kind: Kind::NameNotFound(()),
                    node: None,
                },
            ),
        };
        self.pairing = Some(Attempt {
            id,
            retry: ui::intent::Intent::AddMachineByName(name.clone()),
            name,
            link: None,
            stage,
        });
    }

    pub(super) fn resolved(&mut self, attempt: u64, addresses: &[IpAddr], out: &mut Vec<Action>) {
        let Some(pairing) = self
            .pairing
            .as_mut()
            .filter(|pairing| pairing.id == attempt && matches!(pairing.stage, Stage::Resolving))
        else {
            return;
        };
        pairing.stage = match tailscale_address(addresses) {
            Some(address) => {
                out.push(Action::PairProbe {
                    attempt,
                    address: SocketAddr::new(address, PORT),
                    pin: None,
                });
                Stage::Probing(address)
            }
            None => Stage::Failed {
                kind: Kind::NameNotFound(()),
                node: None,
            },
        };
    }

    pub(super) fn pair_probed(
        &mut self,
        now_us: u64,
        attempt: u64,
        outcome: ProbeOutcome,
        out: &mut Vec<Action>,
    ) {
        let Some(mut pairing) = self.pairing.take_if(|pairing| pairing.id == attempt) else {
            return;
        };
        let Stage::Probing(address) = pairing.stage else {
            self.pairing = Some(pairing);
            return;
        };
        let result = match outcome {
            ProbeOutcome::Found {
                welcome,
                directory,
                fingerprint,
            } => self
                .paired(&pairing, address, *welcome, fingerprint, out)
                .map(|node| self.directory.answered(now_us, &node, directory)),
            ProbeOutcome::Rejected(Problem::HostKeyChanged) => Err(refused(Kind::PairingKeyMismatch(()))),
            ProbeOutcome::Rejected(rejected) => {
                Err(refused(problem::classify(rejected, problem::unknown_hint)))
            }
            ProbeOutcome::Unreachable => Err(refused(Kind::HostUnreachable(()))),
        };
        if let Err((kind, node)) = result {
            pairing.stage = Stage::Failed { kind, node };
            self.pairing = Some(pairing);
        }
    }

    fn paired(
        &mut self,
        pairing: &Attempt,
        address: IpAddr,
        welcome: wire::Welcome,
        fingerprint: Option<Fingerprint>,
        out: &mut Vec<Action>,
    ) -> Result<String, Refusal> {
        let node = welcome.stable_node_id.clone();
        let mut record = self.hosts.record(&node);
        record.pin = match (&pairing.link, record.pin) {
            (Some(link), _) if link.node_id != node => return Err(refused(Kind::PairingKeyMismatch(()))),
            (Some(link), _) => Some(link.key),
            (None, _) if node.is_empty() => return Err(refused(problem::unexpected("pairing-node-id"))),
            (None, Some(pinned)) if fingerprint != Some(pinned) => {
                self.nodes.entry(node.clone()).or_default().reach = Reach::Rejected(Problem::HostKeyChanged);
                return Err((Kind::HostKeyChanged(()), Some(node)));
            }
            (None, pinned) => pinned.or(fingerprint),
        };
        record.address = Some(address);
        self.welcomed(&node, welcome, record, out);
        Ok(node)
    }

    pub(super) fn pairing_view(&self) -> ui::Pairing {
        let Some(pairing) = &self.pairing else {
            return ui::Pairing::default();
        };
        let problem = match &pairing.stage {
            Stage::Failed { kind, node } => {
                let machine = node.as_deref().unwrap_or_default();
                let retry = intent(pairing.retry.clone());
                let subject = Subject {
                    machine,
                    os: self.os_of(machine),
                    ended: None,
                    pinned: self
                        .hosts
                        .hosts
                        .get(machine)
                        .and_then(|record| record.pin.as_ref()),
                    retry: Some(&retry),
                };
                Some(remedy::problem(kind.clone(), &subject))
            }
            Stage::Resolving | Stage::Probing(_) => None,
        };
        ui::Pairing {
            name: pairing.name.clone(),
            checking: problem.is_none(),
            problem,
            ..ui::Pairing::default()
        }
    }
}
