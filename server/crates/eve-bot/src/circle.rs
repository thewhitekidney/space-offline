//! **Who a bot shares what it knows with.** The bots of one process keep
//! boards: signatures scanned down, systems with danger in them, sites whose
//! guards are dead, what the pilots of a war saw. A player hears such things
//! from the corporation and its friends, and never from a rival. So every
//! entry on a board carries the [`Group`] of the bot that posted it, and a
//! bot reads only what its [`Circle`] lets it.
//!
//! - The group is the player corporation, or the pilot alone when it is in
//!   none or in an NPC corporation ([`group_of`]).
//! - The circle adds the groups that share with it: the corporations of its
//!   alliance, and those that hold it blue while it holds them blue
//!   ([`crate::corpmind::HallState::shares_with`]). Both ways, because what
//!   is read is the other side's to give.
//! - The driver hands the bot's friends to its [`crate::Conn`]
//!   ([`crate::Conn::set_allies`]); a script reads [`crate::Conn::circle`],
//!   whose own group is always the session's.
//!
//! What is said in Local is public, and so is what stands in a market or a
//! contract: neither passes through here.

use crate::society::{Group, is_player_corp};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

/// How often a bot reads its friends again **[A]**: a corporation joined or a
/// contact set to blue takes effect within this. Falsified by bots that act
/// on a former ally's word long after the break.
pub const REFRESH: Duration = Duration::from_secs(60);

/// The group a pilot posts as.
pub fn group_of(character: i64, corp: Option<i64>) -> Group {
    corp.filter(|&c| is_player_corp(c)).unwrap_or(character)
}

/// One bot's own group and those that share with it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Circle {
    own: Group,
    allies: Arc<BTreeSet<Group>>,
}

impl Circle {
    pub fn new(own: Group, allies: Arc<BTreeSet<Group>>) -> Circle {
        Circle { own, allies }
    }

    /// A group with no friends.
    pub fn alone(own: Group) -> Circle {
        Circle::new(own, Arc::default())
    }

    /// The group this bot posts as.
    pub fn own(&self) -> Group {
        self.own
    }

    /// May this bot read what `poster` posted?
    pub fn reads(&self, poster: Group) -> bool {
        poster == self.own || self.allies.contains(&poster)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Three groups: `ME` and `ALLY` share, `RIVAL` does not.
    pub(crate) const ME: Group = 98_000_001;
    pub(crate) const ALLY: Group = 98_000_002;
    pub(crate) const RIVAL: Group = 98_000_003;

    pub(crate) fn mine() -> Circle {
        Circle::new(ME, Arc::new([ALLY].into()))
    }

    #[test]
    fn a_pilot_posts_for_its_player_corporation_or_for_itself() {
        let pilot = 90_000_001;
        assert_eq!(group_of(pilot, Some(ME)), ME);
        assert_eq!(group_of(pilot, Some(1_000_045)), pilot, "an NPC one");
        assert_eq!(group_of(pilot, None), pilot);
    }

    #[test]
    fn a_circle_reads_its_own_and_its_allies_words_only() {
        for (circle, poster, want) in [
            (mine(), ME, true),
            (mine(), ALLY, true),
            (mine(), RIVAL, false),
            (Circle::alone(ME), ME, true),
            (Circle::alone(ME), ALLY, false),
        ] {
            assert_eq!(circle.reads(poster), want, "{circle:?} {poster}");
        }
    }
}
