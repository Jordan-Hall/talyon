//! A heat column in a few hundred bytes instead of several thousand.
//!
//! A host keeps hours of one-second columns so members can scroll back. As
//! [`HeatColumn`]s most of that is empty or small cells at four bytes each;
//! packed, every number is a LEB128 varint (signed ones zigzagged) and a run
//! of empty cells is a zero and its length. [`PackedHeat::unpack`] gives back
//! the same column.
use alloc::boxed::Box;
use alloc::vec::Vec;

use crate::engine::HeatColumn;
use crate::types::MAX_VENUES;

/// One [`HeatColumn`], packed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackedHeat(Box<[u8]>);

fn put(b: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        b.push(v as u8 | 0x80);
        v >>= 7;
    }
    b.push(v as u8);
}

fn put_i(b: &mut Vec<u8>, v: i64) {
    put(b, ((v << 1) ^ (v >> 63)) as u64);
}

struct Reader<'a>(core::slice::Iter<'a, u8>);

impl Reader<'_> {
    fn u(&mut self) -> u64 {
        let (mut v, mut shift) = (0u64, 0);
        for b in self.0.by_ref() {
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
        }
        v
    }
    fn i(&mut self) -> i64 {
        let z = self.u();
        (z >> 1) as i64 ^ -((z & 1) as i64)
    }
}

impl PackedHeat {
    pub fn pack(c: &HeatColumn) -> Self {
        let mut b = Vec::with_capacity(2048);
        for v in [c.t_ms, c.dur_ms, c.tick, c.p0] {
            put_i(&mut b, v);
        }
        for v in 0..MAX_VENUES {
            // The touch sits near the column; a missing one (0) is far from it.
            put_i(&mut b, c.best_bid[v].wrapping_sub(c.p0));
            put_i(&mut b, c.best_ask[v].wrapping_sub(c.p0));
            put_i(&mut b, c.bid_depth[v]);
            put_i(&mut b, c.ask_depth[v]);
        }
        for s in &c.scales {
            put(&mut b, s.lo);
            put(&mut b, s.hi);
        }
        for cells in &c.cells {
            put(&mut b, cells.len() as u64);
            let mut i = 0;
            while i < cells.len() {
                put(&mut b, u64::from(cells[i]));
                if cells[i] == 0 {
                    let run = cells[i..].iter().take_while(|q| **q == 0).count();
                    put(&mut b, run as u64);
                    i += run;
                } else {
                    i += 1;
                }
            }
        }
        PackedHeat(b.as_slice().into())
    }

    pub fn unpack(&self) -> HeatColumn {
        let mut r = Reader(self.0.iter());
        let mut c = HeatColumn {
            t_ms: r.i(),
            dur_ms: r.i(),
            tick: r.i(),
            p0: r.i(),
            cells: Default::default(),
            best_bid: [0; MAX_VENUES],
            best_ask: [0; MAX_VENUES],
            bid_depth: [0; MAX_VENUES],
            ask_depth: [0; MAX_VENUES],
            scales: Default::default(),
        };
        for v in 0..MAX_VENUES {
            c.best_bid[v] = c.p0.wrapping_add(r.i());
            c.best_ask[v] = c.p0.wrapping_add(r.i());
            c.bid_depth[v] = r.i();
            c.ask_depth[v] = r.i();
        }
        for s in &mut c.scales {
            s.lo = r.u();
            s.hi = r.u();
        }
        for cells in &mut c.cells {
            let n = r.u() as usize;
            cells.reserve_exact(n);
            while cells.len() < n {
                let q = r.u() as u32;
                let run = if q == 0 { r.u().max(1) as usize } else { 1 };
                cells.resize((cells.len() + run).min(n), q);
            }
        }
        c
    }

    /// Heap bytes held.
    pub fn bytes(&self) -> usize {
        self.0.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scale::Scale;
    use alloc::vec;

    #[test]
    fn any_column_comes_back_the_same() {
        let mut c = HeatColumn {
            t_ms: 1_800_000_000_000,
            dur_ms: 1_000,
            tick: 100,
            p0: -8_000_000,
            cells: [
                vec![0, 0, 0, 1, 127, 128, u32::MAX, 0],
                vec![],
                vec![0; 601],
                vec![5],
            ],
            best_bid: [8_000_000, 0, i64::MIN, 1],
            best_ask: [8_000_100, 0, i64::MAX, 2],
            bid_depth: [0, 1, 2, i64::MAX],
            ask_depth: [3, 0, 0, 0],
            scales: [Scale { lo: 1, hi: 2 }; 1 << MAX_VENUES],
        };
        c.scales[3] = Scale {
            lo: 0,
            hi: u64::MAX,
        };
        assert_eq!(PackedHeat::pack(&c).unpack(), c);
    }
}
