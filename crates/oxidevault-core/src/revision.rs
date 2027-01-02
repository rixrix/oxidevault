//! A salted, content-derived revision of one entry, so a timed approval can end when the entry
//! it covers changes in any way.
//!
//! The revision is a SHA-256 digest over a length-prefixed encoding of the entry's place in
//! the group tree and everything a person can edit on it. It derives from vault content only,
//! never from a counter in memory, so an unchanged entry has the same revision after a save,
//! a lock and a reopen. Secret values are fed to the hasher by reference and never copied.
//! @see docs/specs/320-approvals/spec.md [FR-3]
//! @see docs/specs/320-approvals/design.md [DES-GRANT]

use std::collections::HashMap;

use chrono::NaiveDateTime;
use hmac::digest::CtOutput;
use keepass::db::{AutoType, Color, CustomDataItem, CustomDataValue, DataTransferObfuscation, EntryRef, Icon, Value};
use sha2::{Digest, Sha256};

use crate::entries::{self, to_timestamp};
use crate::groups;
use crate::model::{AccessRevision, AccessRevisionError, EntryId, GroupId, Timestamp};
use crate::vault::Vault;

/// Separates this digest from every other use of SHA-256 over vault data.
const DOMAIN: &[u8] = b"oxidevault/access-entry-revision";
/// Raise when the encoding changes, so revisions from different encodings never compare equal.
const VERSION: u32 = 1;

/// Feeds an unambiguous encoding to the hasher: every variable-length item carries its length,
/// and every list carries its count, so no bytes can shift from one item into the next.
struct Encoder(Sha256);

impl Encoder {
    fn bytes(&mut self, bytes: &[u8]) {
        self.len(bytes.len());
        self.0.update(bytes);
    }

    fn len(&mut self, n: usize) {
        // usize is at most 64 bits on every supported target, so this never saturates.
        self.0.update(u64::try_from(n).unwrap_or(u64::MAX).to_be_bytes());
    }

    fn flag(&mut self, on: bool) {
        self.0.update([u8::from(on)]);
    }

    /// Identifiers are UUIDs, always 16 bytes, so they need no length prefix.
    fn uuid(&mut self, id: &[u8; 16]) {
        self.0.update(id);
    }

    fn time(&mut self, t: NaiveDateTime) {
        self.0.update(to_timestamp(t).to_be_bytes());
    }

    fn opt_time(&mut self, t: Option<NaiveDateTime>) {
        self.flag(t.is_some());
        if let Some(t) = t {
            self.time(t);
        }
    }

    fn opt_group(&mut self, id: Option<GroupId>) {
        self.flag(id.is_some());
        if let Some(id) = id {
            self.uuid(id.uuid().as_bytes());
        }
    }

    fn opt_color(&mut self, color: Option<&Color>) {
        self.flag(color.is_some());
        if let Some(c) = color {
            self.0.update([c.r, c.g, c.b]);
        }
    }

    /// A missing text and an empty one are the same to a person, and the file format may turn
    /// one into the other on a save, so both encode as empty.
    fn text(&mut self, text: Option<&str>) {
        self.bytes(text.unwrap_or_default().as_bytes());
    }
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// Compute the revision of an available entry at the supplied UTC time.
///
/// Covers, in this order, after the domain label, the encoding version and the salt:
/// 1. the entry identifier;
/// 2. each group from the entry's parent up to the root: its identifier, the time it last
///    moved and the group it moved from, so a move of the entry or of any containing group,
///    and a move there and back, changes the revision;
/// 3. whether the entry is in the recycle bin, and the group it last moved from;
/// 4. the creation, last modification and location-changed times, the expires flag and the
///    expiry time;
/// 5. the tags, sorted;
/// 6. every field, standard and custom, sorted by name: its name, whether it is protected and
///    its value;
/// 7. every attachment, sorted by name: its name, whether it is protected and its content;
/// 8. the icon, the foreground and background colours, the URL override and the password
///    quality check flag;
/// 9. the auto-type settings, keeping the order of window associations, which decides which
///    one matches first;
/// 10. the custom data, sorted by key: each key, value and modification time.
///
/// Not covered: history versions, which are not the entry's current content (restoring one
/// changes the current content, which is covered); the last access time and usage count, which
/// change on use rather than on edit; and group names, so renaming a group does not end an
/// approval.
pub(crate) fn access_entry_revision(
    vault: &Vault,
    id: EntryId,
    salt: &[u8],
    at: Timestamp,
) -> Result<AccessRevision, AccessRevisionError> {
    if salt.len() < AccessRevision::MIN_SALT_LEN {
        return Err(AccessRevisionError::SaltTooShort);
    }
    // The same refusal as every other access read: a missing, recycled or expired entry
    // has no revision, so the caller ends the approval.
    let entry = entries::access_entry(vault, id, at)?;
    let in_bin = groups::in_recycle_bin(vault, entry.parent().id());
    Ok(digest(&entry, salt, in_bin))
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
fn digest(entry: &EntryRef<'_>, salt: &[u8], in_bin: bool) -> AccessRevision {
    let mut e = Encoder(Sha256::new());
    e.bytes(DOMAIN);
    e.0.update(VERSION.to_be_bytes());
    e.bytes(salt);
    e.uuid(entry.id().uuid().as_bytes());

    ancestors(&mut e, entry);
    e.flag(in_bin);
    e.opt_group(entry.previous_parent().map(|g| g.id()));

    let times = &entry.times;
    e.opt_time(times.creation);
    e.opt_time(times.last_modification);
    e.opt_time(times.location_changed);
    e.0.update([match times.expires {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    }]);
    e.time(times.expiry);

    let mut tags: Vec<&str> = entry.tags.iter().map(String::as_str).collect();
    tags.sort_unstable();
    e.len(tags.len());
    for tag in tags {
        e.bytes(tag.as_bytes());
    }

    // Borrowed references only: the values stay in the vault's own protected storage.
    let mut fields: Vec<(&str, &Value<String>)> = entry.fields.iter().map(|(k, v)| (k.as_str(), v)).collect();
    fields.sort_unstable_by_key(|(name, _)| *name);
    e.len(fields.len());
    for (name, value) in fields {
        e.bytes(name.as_bytes());
        e.flag(value.is_protected());
        e.bytes(value.get().as_bytes());
    }

    let mut attachments: Vec<_> = entry.attachments_named().collect();
    attachments.sort_unstable_by_key(|(name, _)| *name);
    e.len(attachments.len());
    for (name, attachment) in attachments {
        e.bytes(name.as_bytes());
        e.flag(attachment.data.is_protected());
        e.bytes(attachment.data.get());
    }

    match entry.icon() {
        None => e.0.update([0]),
        Some(Icon::BuiltIn(n)) => {
            e.0.update([1]);
            e.len(*n);
        }
        Some(Icon::Custom(c)) => {
            e.0.update([2]);
            e.uuid(c.uuid().as_bytes());
        }
    }
    e.opt_color(entry.foreground_color.as_ref());
    e.opt_color(entry.background_color.as_ref());
    e.text(entry.override_url.as_deref());
    e.flag(entry.quality_check);

    autotype(&mut e, entry.autotype.as_ref());
    custom_data(&mut e, &entry.custom_data);

    AccessRevision(CtOutput::new(e.0.finalize()))
}

/// The chain from the entry's parent up to the root, nearest first.
fn ancestors(e: &mut Encoder, entry: &EntryRef<'_>) {
    let db = entry.database();
    let parent_of = |id: &GroupId| db.group(*id).and_then(|g| g.parent().map(|p| p.id()));
    let chain: Vec<_> = std::iter::successors(Some(entry.parent().id()), parent_of)
        .filter_map(|id| db.group(id))
        .collect();
    e.len(chain.len());
    for group in chain {
        e.uuid(group.id().uuid().as_bytes());
        e.opt_time(group.times.location_changed);
        e.opt_group(group.previous_parent().map(|p| p.id()));
    }
}

fn autotype(e: &mut Encoder, autotype: Option<&AutoType>) {
    e.flag(autotype.is_some());
    let Some(at) = autotype else { return };
    e.flag(at.enabled);
    e.text(at.default_sequence.as_deref());
    e.flag(matches!(
        at.data_transfer_obfuscation,
        DataTransferObfuscation::UseClipboard
    ));
    e.len(at.associations.len());
    for association in &at.associations {
        e.bytes(association.window.as_bytes());
        e.bytes(association.sequence.as_bytes());
    }
}

fn custom_data(e: &mut Encoder, data: &HashMap<String, CustomDataItem>) {
    let mut items: Vec<(&str, &CustomDataItem)> = data.iter().map(|(k, v)| (k.as_str(), v)).collect();
    items.sort_unstable_by_key(|(key, _)| *key);
    e.len(items.len());
    for (key, item) in items {
        e.bytes(key.as_bytes());
        match &item.value {
            None => e.0.update([0]),
            Some(CustomDataValue::String(s)) => {
                e.0.update([1]);
                e.bytes(s.as_bytes());
            }
            Some(CustomDataValue::Binary(b)) => {
                e.0.update([2]);
                e.bytes(b);
            }
        }
        e.opt_time(item.last_modification_time);
    }
}

#[cfg(test)]
mod tests {
    use keepass::Database;
    use keepass::db::{AutoTypeAssociation, Entry, EntryMut, History, Times};

    use super::*;

    const SALT: &[u8] = b"synthetic-test-salt-0001";

    /// An empty entry with fixed times. Every build clones it, so two revisions differ only
    /// in what `fill` writes.
    fn base() -> (Database, EntryId) {
        let mut db = Database::new();
        let mut root = db.root_mut();
        let mut entry = root.add_entry();
        let id = entry.id();
        let fixed = Times::epoch();
        entry.times.creation = Some(fixed);
        entry.times.last_modification = Some(fixed);
        entry.times.location_changed = Some(fixed);
        entry.times.expiry = fixed;
        (db, id)
    }

    fn revision_of(base: &(Database, EntryId), fill: impl FnOnce(&mut EntryMut<'_>)) -> AccessRevision {
        let (mut db, id) = (base.0.clone(), base.1);
        fill(&mut db.entry_mut(id).expect("entry in base"));
        digest(&db.entry(id).expect("entry in base"), SALT, false)
    }

    fn fields(pairs: &'static [(&'static str, &'static str)]) -> impl FnOnce(&mut EntryMut<'_>) {
        move |e| {
            for (name, value) in pairs {
                e.set_protected(*name, *value);
            }
        }
    }

    fn tags(tags: &'static [&'static str]) -> impl FnOnce(&mut EntryMut<'_>) {
        move |e| e.tags = tags.iter().map(|t| (*t).to_owned()).collect()
    }

    #[test]
    fn bytes_shifted_between_items_give_a_different_revision() {
        let base = base();
        // Each pair gives the same bytes if names, values and items are simply concatenated.
        let cases = [
            (
                revision_of(&base, fields(&[("ab", "c")])),
                revision_of(&base, fields(&[("a", "bc")])),
            ),
            (
                revision_of(&base, fields(&[("a", "bc"), ("d", "e")])),
                revision_of(&base, fields(&[("a", "b"), ("cd", "e")])),
            ),
            (
                revision_of(&base, tags(&["ab", "c"])),
                revision_of(&base, tags(&["a", "bc"])),
            ),
            (
                revision_of(&base, tags(&["a"])),
                revision_of(&base, fields(&[("a", "")])),
            ),
        ];
        for (index, (left, right)) in cases.into_iter().enumerate() {
            assert!(left != right, "case {index} collided");
        }
        // The build is deterministic, so the differences above come from the encoding alone.
        assert!(revision_of(&base, fields(&[("ab", "c")])) == revision_of(&base, fields(&[("ab", "c")])));
    }

    fn association(window: &str, sequence: &str) -> AutoTypeAssociation {
        AutoTypeAssociation {
            window: window.into(),
            sequence: sequence.into(),
        }
    }

    type Fill = Box<dyn FnOnce(&mut EntryMut<'_>)>;

    fn attach(e: &mut EntryMut<'_>, name: &str, data: Value<Vec<u8>>) {
        e.add_attachment(name, data);
    }

    #[test]
    fn every_covered_item_changes_the_revision() {
        let base = base();
        let later = Times::epoch() + chrono::Duration::seconds(1);
        let start: Fill = Box::new(|e| {
            e.set_protected("Password", "sample");
            e.add_attachment("a.bin", Value::unprotected(vec![1]));
        });
        let edits: Vec<(&str, Fill)> = vec![
            ("password value", Box::new(|e| e.set_protected("Password", "sample2"))),
            (
                "field protection",
                Box::new(|e| e.set_unprotected("Password", "sample")),
            ),
            ("field added", Box::new(|e| e.set_unprotected("extra", ""))),
            (
                "attachment content",
                Box::new(|e| attach(e, "a.bin", Value::unprotected(vec![2]))),
            ),
            (
                "attachment protection",
                Box::new(|e| attach(e, "a.bin", Value::protected(vec![1]))),
            ),
            (
                "attachment added",
                Box::new(|e| attach(e, "b.bin", Value::unprotected(vec![]))),
            ),
            ("tag", Box::new(|e| e.tags.push("t".into()))),
            ("creation", Box::new(move |e| e.times.creation = Some(later))),
            (
                "modification",
                Box::new(move |e| e.times.last_modification = Some(later)),
            ),
            (
                "location changed",
                Box::new(move |e| e.times.location_changed = Some(later)),
            ),
            ("expires", Box::new(|e| e.times.expires = Some(true))),
            ("expiry", Box::new(move |e| e.times.expiry = later)),
            ("icon", Box::new(|e| e.set_icon_builtin(1))),
            (
                "foreground",
                Box::new(|e| e.foreground_color = Some(Color { r: 1, g: 0, b: 0 })),
            ),
            (
                "background",
                Box::new(|e| e.background_color = Some(Color { r: 1, g: 0, b: 0 })),
            ),
            (
                "URL override",
                Box::new(|e| e.override_url = Some("cmd://sample".into())),
            ),
            ("quality check", Box::new(|e| e.quality_check = !e.quality_check)),
            ("auto-type", Box::new(|e| e.autotype = Some(AutoType::default()))),
            (
                "auto-type association added",
                Box::new(|e| {
                    e.autotype = Some(AutoType {
                        associations: vec![association("b", ""), association("a", "")],
                        ..AutoType::default()
                    });
                }),
            ),
            (
                "custom data",
                Box::new(|e| {
                    e.custom_data.insert(
                        "k".into(),
                        CustomDataItem {
                            value: Some(CustomDataValue::String("v".into())),
                            last_modification_time: None,
                        },
                    );
                }),
            ),
        ];
        let mut seen: Vec<(&str, AccessRevision)> = vec![("start", revision_of(&base, start))];
        for (name, edit) in edits {
            let revision = revision_of(&base, |e| {
                e.set_protected("Password", "sample");
                e.add_attachment("a.bin", Value::unprotected(vec![1]));
                edit(e);
            });
            if let Some((earlier, _)) = seen.iter().find(|(_, r)| *r == revision) {
                panic!("{name} gave the same revision as {earlier}");
            }
            seen.push((name, revision));
        }
    }

    #[test]
    fn salt_and_recycle_state_change_the_revision() {
        let (db, id) = base();
        let entry = db.entry(id).expect("entry in base");
        let plain = digest(&entry, SALT, false);
        assert!(plain == digest(&entry, SALT, false));
        assert!(plain != digest(&entry, b"synthetic-test-salt-0002", false));
        assert!(plain != digest(&entry, SALT, true));
    }

    fn later() -> NaiveDateTime {
        Times::epoch() + chrono::Duration::seconds(1)
    }

    /// `Root/Child/entry`, plus an unrelated `Other` group under the root, with fixed times.
    struct Nested {
        db: Database,
        entry: EntryId,
        child: GroupId,
        other: GroupId,
    }

    fn nested() -> Nested {
        let (mut db, entry) = base();
        let child = db.root_mut().add_group().id();
        let other = db.root_mut().add_group().id();
        db.entry_mut(entry)
            .expect("entry in base")
            .move_to(child)
            .expect("child exists");
        Nested {
            db,
            entry,
            child,
            other,
        }
    }

    fn revision_in(db: &Database, id: EntryId) -> AccessRevision {
        digest(&db.entry(id).expect("entry in database"), SALT, false)
    }

    #[test]
    fn auto_type_association_order_changes_the_revision() {
        // The code keeps the order of associations, because the first match wins, so a reorder
        // is a change.
        let with = |first: (&'static str, &'static str), second: (&'static str, &'static str)| {
            move |e: &mut EntryMut<'_>| {
                e.autotype = Some(AutoType {
                    associations: vec![association(first.0, first.1), association(second.0, second.1)],
                    ..AutoType::default()
                });
            }
        };
        let base = base();
        let forward = revision_of(&base, with(("a", ""), ("b", "")));
        let reversed = revision_of(&base, with(("b", ""), ("a", "")));
        assert!(forward != reversed);
        assert!(forward == revision_of(&base, with(("a", ""), ("b", ""))));
    }

    #[test]
    fn entry_previous_parent_alone_changes_the_revision() {
        let mut n = nested();
        let before = revision_in(&n.db, n.entry);
        // Away and back leaves the parent and every time as they were.
        let mut entry = n.db.entry_mut(n.entry).expect("entry");
        entry.move_to(n.other).expect("other exists");
        entry.move_to(n.child).expect("child exists");
        assert_eq!(n.db.entry(n.entry).expect("entry").parent().id(), n.child);
        assert!(before != revision_in(&n.db, n.entry));
    }

    #[test]
    fn ancestor_location_changed_time_alone_changes_the_revision() {
        let mut n = nested();
        let before = revision_in(&n.db, n.entry);
        n.db.group_mut(n.child).expect("child").times.location_changed = Some(later());
        assert!(before != revision_in(&n.db, n.entry), "parent group");
        let before = revision_in(&n.db, n.entry);
        n.db.root_mut().times.location_changed = Some(later());
        assert!(before != revision_in(&n.db, n.entry), "root group");
    }

    #[test]
    fn ancestor_previous_parent_alone_changes_the_revision() {
        let mut n = nested();
        let before = revision_in(&n.db, n.entry);
        let root = n.db.root().id();
        let mut child = n.db.group_mut(n.child).expect("child");
        child.move_to(n.other).expect("other exists");
        child.move_to(root).expect("root exists");
        assert!(before != revision_in(&n.db, n.entry));
    }

    #[test]
    fn custom_icon_and_built_in_icon_index_change_the_revision() {
        let base = base();
        let none = revision_of(&base, |_| {});
        let custom_a = revision_of(&base, |e| {
            e.set_icon_custom_new(vec![1, 2, 3]);
        });
        assert!(custom_a != none, "custom icon added");
        // The identifier is random per icon, so the same bytes under a new icon differ too.
        let custom_b = revision_of(&base, |e| {
            e.set_icon_custom_new(vec![1, 2, 3]);
        });
        assert!(custom_a != custom_b, "another custom icon");
        let one = revision_of(&base, |e| e.set_icon_builtin(1));
        let two = revision_of(&base, |e| e.set_icon_builtin(2));
        assert!(one != two && one != none && two != none, "built-in index");
    }

    #[test]
    fn each_auto_type_setting_changes_the_revision() {
        type Change = fn(&mut AutoType);
        let plain = |change: Change| {
            move |e: &mut EntryMut<'_>| {
                let mut at = AutoType {
                    associations: vec![association("window", "{USERNAME}")],
                    ..AutoType::default()
                };
                change(&mut at);
                e.autotype = Some(at);
            }
        };
        let base = base();
        let reference = revision_of(&base, plain(|_| {}));
        let changes: [(&str, Change); 5] = [
            ("enabled", |a| a.enabled = true),
            ("default sequence", |a| a.default_sequence = Some("{PASSWORD}".into())),
            ("obfuscation", |a| {
                a.data_transfer_obfuscation = DataTransferObfuscation::UseClipboard;
            }),
            ("association window text", |a| a.associations[0].window = "other".into()),
            ("association sequence text", |a| {
                a.associations[0].sequence = "{PASSWORD}".into();
            }),
        ];
        for (name, change) in changes {
            assert!(reference != revision_of(&base, plain(change)), "{name}");
        }
    }

    #[test]
    fn custom_data_value_kind_and_time_each_change_the_revision() {
        let item = |value: Option<CustomDataValue>, time: Option<NaiveDateTime>| {
            move |e: &mut EntryMut<'_>| {
                e.custom_data.insert(
                    "k".into(),
                    CustomDataItem {
                        value,
                        last_modification_time: time,
                    },
                );
            }
        };
        let base = base();
        let string = || Some(CustomDataValue::String("v".into()));
        let reference = revision_of(&base, item(string(), Some(Times::epoch())));
        // The same bytes as a binary value, and the same value an instant later.
        let binary = revision_of(
            &base,
            item(Some(CustomDataValue::Binary(b"v".to_vec())), Some(Times::epoch())),
        );
        assert!(reference != binary, "value kind");
        assert!(reference != revision_of(&base, item(string(), Some(later()))), "time");
        assert!(reference != revision_of(&base, item(string(), None)), "time removed");
        assert!(
            reference != revision_of(&base, item(None, Some(Times::epoch()))),
            "value removed"
        );
    }

    #[test]
    fn a_new_history_version_leaves_the_revision_alone() {
        let base = base();
        let before = revision_of(&base, fields(&[("Password", "current")]));
        let after = revision_of(&base, |e| {
            e.set_protected("Password", "current");
            let mut old: Entry = (**e).clone();
            old.set_protected("Password", "older");
            e.history.get_or_insert_with(History::default).add_entry(old);
        });
        assert!(before == after);
    }

    #[test]
    fn last_access_time_and_usage_count_leave_the_revision_alone() {
        let base = base();
        let before = revision_of(&base, |_| {});
        assert!(
            before == revision_of(&base, |e| e.times.last_access = Some(later())),
            "last access"
        );
        assert!(
            before == revision_of(&base, |e| e.times.usage_count = Some(7)),
            "usage count"
        );
    }

    #[test]
    fn a_missing_text_and_an_empty_one_give_the_same_revision() {
        let base = base();
        // The code encodes both as empty, for the override URL and the default sequence alike.
        assert!(
            revision_of(&base, |_| {}) == revision_of(&base, |e| e.override_url = Some(String::new())),
            "override URL"
        );
        let sequence = |value: Option<String>| {
            move |e: &mut EntryMut<'_>| {
                e.autotype = Some(AutoType {
                    default_sequence: value,
                    ..AutoType::default()
                });
            }
        };
        assert!(
            revision_of(&base, sequence(None)) == revision_of(&base, sequence(Some(String::new()))),
            "default sequence"
        );
        assert!(revision_of(&base, sequence(None)) != revision_of(&base, sequence(Some("x".into()))));
    }

    #[test]
    fn the_same_content_under_two_entry_identifiers_gives_different_revisions() {
        let (mut db, first) = base();
        let second = EntryId::new();
        let fixed = Times::epoch();
        {
            let mut root = db.root_mut();
            let mut entry = root.add_entry_with_id(second).expect("new identifier");
            entry.times.creation = Some(fixed);
            entry.times.last_modification = Some(fixed);
            entry.times.location_changed = Some(fixed);
            entry.times.expiry = fixed;
        }
        for id in [first, second] {
            db.entry_mut(id).expect("entry").set_protected("Password", "sample");
        }
        assert!(revision_in(&db, first) != revision_in(&db, second));
    }

    #[test]
    fn a_field_moved_between_protected_and_unprotected_gives_a_different_revision() {
        let base = base();
        let protected = revision_of(&base, |e| e.set_protected("Password", "sample"));
        let unprotected = revision_of(&base, |e| e.set_unprotected("Password", "sample"));
        assert!(protected != unprotected);
    }
}
