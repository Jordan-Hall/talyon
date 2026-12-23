//! Cards side by side where there is room, each as high as it needs: the next
//! card goes under the shorter column, so no gap is left beside a long one.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk4 as gtk;

const GAP: i32 = 14;
/// Narrower than this each, and they go under one another.
const LEAST: i32 = 330;

#[derive(Default)]
pub struct Inner;

/// Where each child goes: (child, x, y, width, height), and how high it all is.
fn places(w: &gtk::Widget, wide: i32) -> (Vec<(gtk::Widget, i32, i32, i32, i32)>, i32) {
    let mut kids = vec![];
    let mut c = w.first_child();
    while let Some(k) = c {
        c = k.next_sibling();
        if k.should_layout() {
            kids.push(k);
        }
    }
    let two = wide >= LEAST * 2 + GAP;
    let each = if two { (wide - GAP) / 2 } else { wide };
    let mut high = vec![0; if two { 2 } else { 1 }];
    let mut all = vec![];
    for k in kids {
        let n = if two && high[1] < high[0] { 1 } else { 0 };
        let each = each.max(k.measure(gtk::Orientation::Horizontal, -1).0);
        let h = k.measure(gtk::Orientation::Vertical, each).1;
        // A card with nothing to say leaves no gap where it was.
        let gap = if high[n] > 0 && h > 0 { GAP } else { 0 };
        all.push((k, n as i32 * (each + GAP), high[n] + gap, each, h));
        high[n] += h + gap;
    }
    (all, high.into_iter().max().unwrap_or(0))
}

#[glib::object_subclass]
impl ObjectSubclass for Inner {
    const NAME: &'static str = "TalyonColumns";
    type Type = Columns;
    type ParentType = gtk::LayoutManager;
}

impl ObjectImpl for Inner {}

impl LayoutManagerImpl for Inner {
    fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
        gtk::SizeRequestMode::HeightForWidth
    }

    fn measure(&self, w: &gtk::Widget, way: gtk::Orientation, other: i32) -> (i32, i32, i32, i32) {
        if way == gtk::Orientation::Horizontal {
            let (mut least, mut c) = (0, w.first_child());
            while let Some(k) = c {
                c = k.next_sibling();
                if k.should_layout() {
                    least = least.max(k.measure(way, -1).0);
                }
            }
            return (least, least.max(LEAST * 2 + GAP), -1, -1);
        }
        let high = places(w, if other < 0 { 10_000 } else { other }).1;
        (high, high, -1, -1)
    }

    fn allocate(&self, w: &gtk::Widget, wide: i32, _: i32, _: i32) {
        for (k, x, y, each, h) in places(w, wide).0 {
            k.size_allocate(&gtk::Allocation::new(x, y, each, h), -1);
        }
    }
}

glib::wrapper! {
    pub struct Columns(ObjectSubclass<Inner>) @extends gtk::LayoutManager;
}

pub fn columns(items: &[&dyn AsRef<gtk::Widget>]) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_layout_manager(Some(glib::Object::new::<Columns>()));
    for w in items {
        b.append(w.as_ref());
    }
    b
}

#[derive(Default)]
pub struct InnerLine;

/// The two halves of a bar, how wide the second wants to be, and whether both
/// fit on one line.
fn halves(w: &gtk::Widget, wide: i32) -> Option<(gtk::Widget, gtk::Widget, i32, bool)> {
    let a = w.first_child()?;
    let b = a.next_sibling()?;
    let across = gtk::Orientation::Horizontal;
    let (left, right) = (a.measure(across, -1).1, b.measure(across, -1).1);
    Some((a, b, right, left + right + 8 <= wide))
}

#[glib::object_subclass]
impl ObjectSubclass for InnerLine {
    const NAME: &'static str = "TalyonOneOrTwoLines";
    type Type = OneOrTwo;
    type ParentType = gtk::LayoutManager;
}

impl ObjectImpl for InnerLine {}

impl LayoutManagerImpl for InnerLine {
    fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
        gtk::SizeRequestMode::HeightForWidth
    }

    fn measure(&self, w: &gtk::Widget, way: gtk::Orientation, other: i32) -> (i32, i32, i32, i32) {
        let across = way == gtk::Orientation::Horizontal;
        let Some((a, b, right, one)) =
            halves(w, if across || other < 0 { i32::MAX } else { other })
        else {
            return (0, 0, -1, -1);
        };
        if across {
            let ((least_a, a_likes, ..), (least_b, b_likes, ..)) =
                (a.measure(way, -1), b.measure(way, -1));
            let (least, both) = (least_a.max(least_b), a_likes + b_likes + 8);
            // Too low for two lines: it has to be wide enough for one.
            let down = gtk::Orientation::Vertical;
            let low = other >= 0 && other < a.measure(down, least).1 + b.measure(down, least).1 + 4;
            return (if low { both } else { least }, both, -1, -1);
        }
        let high = if one {
            a.measure(way, -1).1.max(b.measure(way, right).1)
        } else {
            a.measure(way, other).1 + b.measure(way, other).1 + 4
        };
        (high, high, -1, -1)
    }

    fn allocate(&self, w: &gtk::Widget, wide: i32, high: i32, _: i32) {
        let Some((a, b, right, one)) = halves(w, wide) else {
            return;
        };
        if one {
            a.size_allocate(&gtk::Allocation::new(0, 0, wide - right - 8, high), -1);
            return b.size_allocate(&gtk::Allocation::new(wide - right, 0, right, high), -1);
        }
        let first = a.measure(gtk::Orientation::Vertical, wide).1;
        a.size_allocate(&gtk::Allocation::new(0, 0, wide, first), -1);
        b.size_allocate(
            &gtk::Allocation::new(0, first + 4, wide, high - first - 4),
            -1,
        );
    }
}

glib::wrapper! {
    pub struct OneOrTwo(ObjectSubclass<InnerLine>) @extends gtk::LayoutManager;
}

/// What is shown on the left and what can be pressed on the right; the second
/// goes underneath when there is no room for both.
pub fn one_or_two_lines(left: &gtk::Box, right: &gtk::Box) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    b.set_layout_manager(Some(glib::Object::new::<OneOrTwo>()));
    b.append(left);
    b.append(right);
    b
}

#[derive(Default)]
pub struct InnerWrap {
    gap: std::cell::Cell<i32>,
}

impl InnerWrap {
    /// Where each child goes at this width, line by line, and how high it all is.
    /// Buttons sit at the foot of their line, level with a box that has its name over it.
    fn places(&self, w: &gtk::Widget, wide: i32) -> (Vec<(gtk::Widget, gtk::Allocation)>, i32) {
        let (mut all, mut line): (
            Vec<(gtk::Widget, gtk::Allocation)>,
            Vec<(gtk::Widget, gtk::Allocation)>,
        ) = (vec![], vec![]);
        let (mut x, mut y, mut high, mut c) = (0, 0, 0, w.first_child());
        let mut end = |line: &mut Vec<(gtk::Widget, gtk::Allocation)>, high: i32| {
            for (k, a) in line.drain(..) {
                let down = if k.is::<gtk::Button>() || k.is::<gtk::CheckButton>() {
                    high - a.height()
                } else if k.is::<gtk::Label>() {
                    (high - a.height()) / 2
                } else {
                    0
                };
                all.push((
                    k,
                    gtk::Allocation::new(a.x(), a.y() + down, a.width(), a.height()),
                ));
            }
        };
        while let Some(k) = c {
            c = k.next_sibling();
            if !k.should_layout() {
                continue;
            }
            let (least, likes, ..) = k.measure(gtk::Orientation::Horizontal, -1);
            let each = likes.min(wide).max(least);
            let h = k.measure(gtk::Orientation::Vertical, each).1;
            if x > 0 && x + each > wide {
                end(&mut line, high);
                (x, y, high) = (0, y + high + ROW_GAP, 0);
            }
            line.push((k, gtk::Allocation::new(x, y, each, h)));
            x += each + self.gap.get();
            high = high.max(h);
        }
        end(&mut line, high);
        (all, y + high)
    }
}

const ROW_GAP: i32 = 8;

#[glib::object_subclass]
impl ObjectSubclass for InnerWrap {
    const NAME: &'static str = "TalyonWrap";
    type Type = Wrap;
    type ParentType = gtk::LayoutManager;
}

impl ObjectImpl for InnerWrap {}

impl LayoutManagerImpl for InnerWrap {
    fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
        gtk::SizeRequestMode::HeightForWidth
    }

    fn measure(&self, w: &gtk::Widget, way: gtk::Orientation, other: i32) -> (i32, i32, i32, i32) {
        if way == gtk::Orientation::Vertical {
            let high = self.places(w, if other < 0 { 10_000 } else { other }).1;
            return (high, high, -1, -1);
        }
        let (mut least, mut all, mut c) = (0, 0, w.first_child());
        while let Some(k) = c {
            c = k.next_sibling();
            if k.should_layout() {
                let (l, likes, ..) = k.measure(way, -1);
                least = least.max(l);
                all += likes + if all > 0 { self.gap.get() } else { 0 };
            }
        }
        (least, all.max(least), -1, -1)
    }

    fn allocate(&self, w: &gtk::Widget, wide: i32, _: i32, _: i32) {
        for (k, a) in self.places(w, wide).0 {
            k.size_allocate(&a, -1);
        }
    }
}

glib::wrapper! {
    pub struct Wrap(ObjectSubclass<InnerWrap>) @extends gtk::LayoutManager;
}

/// One after another at their own widths, and onto the next line when there is
/// no room. GTK's own FlowBox claims one line's height and draws them all in a
/// single column over what follows, unless it fills the page.
pub fn wrapped(gap: i32, items: &[&dyn AsRef<gtk::Widget>]) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let l = glib::Object::new::<Wrap>();
    l.imp().gap.set(gap);
    b.set_layout_manager(Some(l));
    for w in items {
        b.append(w.as_ref());
    }
    b
}
