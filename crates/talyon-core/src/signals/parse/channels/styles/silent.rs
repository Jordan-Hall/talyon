//! General, posts outside any topic, and any topic not set up here: chat.
//! Nothing in them is an order or an instruction.

use super::*;

pub(super) static READER: Topic = Topic {
    order: no_order,
    words: None,
    again: &[],
    layer: None,
    as_written: never,
    context: None,
};
