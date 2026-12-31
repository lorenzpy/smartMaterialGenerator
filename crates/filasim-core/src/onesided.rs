// SPDX-License-Identifier: AGPL-3.0-only
//! Supports that push but never pull ([`BcKind::PressOnly`]): a wall, a table, a stop.
//!
//! Every node of the selection stands on a spring along the outward normal. A spring that would have to pull is left out
//! and the part is solved again, until the set of pressing springs no longer changes (the classical iteration for a
//! gaping joint). A node that has let go comes back as soon as it moves into the wall again.

use crate::attach::{Assembled, BcKind, BcSpec};

type Spring = (u32, [f64; 3], f64);

/// More rounds than this mean that the set flips to and fro; the result then counts as not converged.
pub const MAX_ROUNDS: usize = 40;

/// Which springs of the one-sided supports press at the moment.
pub struct OneSided {
    springs: Vec<Spring>,
    one_sided: Vec<usize>,
    pressing: Vec<bool>,
}

impl OneSided {
    /// `None` if no support is one-sided: the problem is linear and one solve is enough.
    pub fn new(bcs: &[BcSpec], asm: &Assembled) -> Option<Self> {
        let of = |(bc, range): (&BcSpec, &std::ops::Range<usize>)| {
            matches!(bc.kind, BcKind::PressOnly(_)).then(|| range.clone())
        };
        let one_sided: Vec<usize> = bcs.iter().zip(&asm.bc_springs).filter_map(of).flatten().collect();
        let springs = asm.problem.springs.clone();
        (!one_sided.is_empty()).then(|| Self { pressing: vec![true; springs.len()], springs, one_sided })
    }

    /// Springs for the next solve.
    pub fn springs(&self) -> Vec<Spring> {
        self.springs.iter().zip(&self.pressing).filter(|(_, p)| **p).map(|(s, _)| *s).collect()
    }

    /// Takes over which nodes press against the wall in the displacement field `u`; returns how many changed.
    pub fn update(&mut self, u: &[f64]) -> usize {
        let mut changed = 0;
        for &i in &self.one_sided {
            let (n, normal, _) = self.springs[i];
            let into_wall: f64 = (0..3).map(|d| u[3 * n as usize + d] * normal[d]).sum();
            let presses = into_wall > 0.0;
            changed += usize::from(presses != self.pressing[i]);
            self.pressing[i] = presses;
        }
        changed
    }

    /// Number of nodes on one-sided supports.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.one_sided.len()
    }

    /// Share of the nodes that press.
    pub fn share(&self) -> f64 {
        self.one_sided.iter().filter(|i| self.pressing[**i]).count() as f64 / self.one_sided.len() as f64
    }
}
