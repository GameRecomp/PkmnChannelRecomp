// SPDX-License-Identifier: MIT
//! How the game keeps a block of 8 KiB on the card: 16 bytes that sum up the rest, and the rest made unreadable, each
//! byte with the one before it (docs/RESEARCH.md, "Saved games").

pub const BLOCK: usize = 8 << 10;
const SUM: usize = 16;

const KEY: [u8; 13] = [
    0x26, 0xff, 0xe8, 0xef, 0x42, 0xd6, 0x01, 0x54, 0x14, 0xa3, 0x80, 0xfd, 0x6e,
];
/// Which bit each bit comes from, the lowest first.
const ORDERS: [[u8; 8]; 7] = [
    [0, 2, 4, 6, 1, 3, 5, 7],
    [1, 7, 2, 0, 5, 4, 3, 6],
    [2, 3, 6, 4, 7, 1, 0, 5],
    [4, 0, 5, 1, 3, 6, 7, 2],
    [3, 5, 1, 7, 6, 2, 4, 0],
    [5, 6, 7, 3, 2, 0, 1, 4],
    [6, 1, 0, 5, 4, 7, 2, 3],
];

fn hidden(before: u8, byte: u8) -> u8 {
    let mixed = before ^ byte ^ KEY[before as usize % KEY.len()];
    let order = &ORDERS[before as usize % ORDERS.len()];
    (0..8).fold(0, |all, i| all | (mixed >> order[i] & 1) << i)
}

fn shown(before: u8, byte: u8) -> u8 {
    let order = &ORDERS[before as usize % ORDERS.len()];
    let mixed = (0..8).fold(0, |all, i| all | (byte >> i & 1) << order[i]);
    before ^ mixed ^ KEY[before as usize % KEY.len()]
}

fn sum(rest: &[u8]) -> [u8; SUM] {
    let mut sum = [
        0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54, 0x32,
        0x10u8,
    ];
    for (i, &b) in rest.iter().enumerate() {
        sum[i % SUM] = sum[i % SUM].wrapping_add(b);
    }
    // No two beside each other are the same.
    for i in 1..SUM {
        if sum[i] == sum[i - 1] {
            sum[i] ^= 0xff;
        }
    }
    sum
}

/// Sum it up and hide it, where it is.
pub fn hide(block: &mut [u8]) {
    let (head, rest) = block.split_at_mut(SUM);
    head.copy_from_slice(&sum(rest));
    let mut before = head[SUM - 1];
    for b in rest {
        *b = hidden(before, *b);
        before = *b;
    }
}

/// What is in it, the sum included; none if it is not whole.
pub fn show(block: &[u8]) -> Option<Vec<u8>> {
    let mut open = block.to_vec();
    for i in SUM..block.len() {
        open[i] = shown(block[i - 1], block[i]);
    }
    (sum(&open[SUM..]) == open[..SUM]).then_some(open)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_and_shown() {
        let mut block: Vec<u8> = (0..BLOCK).map(|i| (i * i >> 3) as u8).collect();
        let before = block.clone();
        hide(&mut block);
        assert_ne!(block[SUM..], before[SUM..]);
        assert_eq!(show(&block).unwrap()[SUM..], before[SUM..]);
        block[4000] ^= 1;
        assert!(show(&block).is_none());
    }
}
