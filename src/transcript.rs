//! The Code screen's transcript as [`CodeState`](crate::code_state::CodeState) keeps it: its items,
//! each with a [`Mark`] that says whether it changed, so a view makes again only the rows that did
//! (a streamed word costs the same in a session of 30 rows and in one of 1,200).
//!
//! It can't show a stale row: the items are private, reading gives `&Item` only, and every way to a
//! `&mut Item` (or to another order) is a method here that gives the item a new revision first.
//! There is no list of places to remember, and no `iter_mut`: a change to several items goes through
//! [`Items::change`], which marks only those it picks. Revisions come from one counter for the whole
//! program, so an item of another transcript never passes for one of this.
//!
//! What a row shows beside its item (a clock, a screenshot's countdown) is the view's to look at:
//! see `ticks` in `qt/src/code_rows.rs`.
use crate::code_state::Item;
use std::ops::{Deref, Index, IndexMut};
use std::sync::atomic::{AtomicU64, Ordering};

/// Which item a row is, and which version of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mark {
    /// The item's own, from when it was added until it's gone.
    pub id: u64,
    /// Another after each change to the item.
    pub rev: u64,
}

fn next() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

impl Mark {
    fn new() -> Mark {
        let n = next();
        Mark { id: n, rev: n }
    }
}

/// The transcript's items, in order. Reads as a slice.
#[derive(Default)]
pub struct Items {
    items: Vec<Item>,
    marks: Vec<Mark>,
}

impl Items {
    /// Each item's mark, in the items' order.
    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    pub fn push(&mut self, it: Item) {
        self.items.push(it);
        self.marks.push(Mark::new());
    }

    pub fn insert(&mut self, at: usize, it: Item) {
        self.items.insert(at, it);
        self.marks.insert(at, Mark::new());
    }

    pub fn remove(&mut self, at: usize) -> Item {
        self.marks.remove(at);
        self.items.remove(at)
    }

    pub fn truncate(&mut self, n: usize) {
        self.items.truncate(n);
        self.marks.truncate(n);
    }

    pub fn clear(&mut self) {
        self.truncate(0);
    }

    /// Keeps the items `keep` says yes to (called once for each, in order).
    pub fn retain(&mut self, mut keep: impl FnMut(&Item) -> bool) {
        let stay: Vec<bool> = self.items.iter().map(&mut keep).collect();
        let (mut a, mut b) = (stay.iter(), stay.iter());
        self.items.retain(|_| a.next() == Some(&true));
        self.marks.retain(|_| b.next() == Some(&true));
    }

    /// The item to change; it counts as changed from now on. Look first (`get`, `iter`), and ask
    /// for it only to change it.
    pub fn get_mut(&mut self, at: usize) -> Option<&mut Item> {
        let it = self.items.get_mut(at)?;
        self.marks[at].rev = next();
        Some(it)
    }

    pub fn last_mut(&mut self) -> Option<&mut Item> {
        self.get_mut(self.items.len().checked_sub(1)?)
    }

    /// Changes each item `which` picks (by its place and itself) with `change`; the others keep
    /// their marks.
    pub fn change(&mut self, which: impl Fn(usize, &Item) -> bool, mut change: impl FnMut(usize, &mut Item)) {
        for i in 0..self.items.len() {
            if which(i, &self.items[i]) {
                change(i, &mut self[i]);
            }
        }
    }
}

impl Deref for Items {
    type Target = [Item];
    fn deref(&self) -> &[Item] {
        &self.items
    }
}

impl<I: std::slice::SliceIndex<[Item]>> Index<I> for Items {
    type Output = I::Output;
    fn index(&self, i: I) -> &I::Output {
        &self.items[i]
    }
}

impl IndexMut<usize> for Items {
    fn index_mut(&mut self, i: usize) -> &mut Item {
        self.get_mut(i).expect("an item of the transcript")
    }
}

impl<'a> IntoIterator for &'a Items {
    type Item = &'a Item;
    type IntoIter = std::slice::Iter<'a, Item>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}

impl From<Vec<Item>> for Items {
    fn from(items: Vec<Item>) -> Items {
        let marks = items.iter().map(|_| Mark::new()).collect();
        Items { items, marks }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Item {
        Item::Text { text: s.into(), id: None }
    }

    fn words(v: &Items) -> String {
        v.iter().map(|i| if let Item::Text { text, .. } = i { text.as_str() } else { "?" }).collect()
    }

    /// Every way to change an item gives it, and only it, a new revision.
    #[test]
    fn every_change_is_marked() {
        let mut v = Items::from(vec![text("a"), text("b"), text("c")]);
        let mut was = v.marks().to_vec();
        let mut step = |v: &mut Items, changed: &[usize]| {
            let now = v.marks().to_vec();
            assert_eq!(now.len(), v.len());
            for (i, (a, b)) in was.iter().zip(&now).enumerate() {
                assert_eq!(a.id, b.id);
                assert_eq!(a.rev != b.rev, changed.contains(&i), "item {i}");
            }
            was = now;
        };
        v[1] = text("B");
        step(&mut v, &[1]);
        *v.get_mut(0).unwrap() = text("A");
        step(&mut v, &[0]);
        *v.last_mut().unwrap() = text("C");
        step(&mut v, &[2]);
        v.change(|i, _| i != 1, |_, it| *it = text("x"));
        step(&mut v, &[0, 2]);
        // looking changes nothing
        assert!(v.get(1).is_some() && v.iter().count() == 3 && v.last().is_some() && v[..2].len() == 2 && v.get_mut(9).is_none());
        step(&mut v, &[]);
        assert_eq!(words(&v), "xBx");
    }

    /// Items that come and go take their marks with them; a new one's was never used before.
    #[test]
    fn marks_follow_their_items() {
        let mut v = Items::from(vec![text("a"), text("b"), text("c"), text("d")]);
        let m = v.marks().to_vec();
        v.insert(1, text("n"));
        let n = v.marks()[1];
        assert!(!m.contains(&n));
        assert_eq!(v.marks(), [m[0], n, m[1], m[2], m[3]]);
        v.remove(0);
        v.retain(|i| !matches!(i, Item::Text { text, .. } if text == "c"));
        assert_eq!((words(&v).as_str(), v.marks()), ("nbd", &[n, m[1], m[3]][..]));
        v.truncate(1);
        assert_eq!(v.marks(), [n]);
        v.clear();
        v.push(text("a"));
        assert!(!m.contains(&v.marks()[0]) && v.marks()[0] != n);
    }
}
