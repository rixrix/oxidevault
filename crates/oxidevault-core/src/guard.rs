//! Preservation guard: decides at unlock whether this vault can be saved without losing data.
//!
//! The `keepass` crate deserialises the vault's inner XML into its own model and silently
//! ignores elements it doesn't know. Saving would then drop them. So before allowing any save
//! we round-trip the untouched vault through the crate in memory and compare:
//!
//! 1. **XML structure** — the original decrypted inner XML against the XML the crate would
//!    write. Every element, attribute and unprotected value must survive. Protected values are
//!    stream-encrypted inside the XML, so only their presence and protection flag are compared.
//! 2. **Model** — the crate's model of the re-written vault must equal the original model. This
//!    covers protected values (compared decrypted) and attachment bytes, which live outside the
//!    XML in KDBX 4.
//!
//! Anything missing, changed or reordered makes the vault read-only. Elements the writer *adds*
//! (defaults the original omitted) are reported but don't block saving: nothing is lost.
//!
//! The probe uses a 1-round AES-KDF so it doesn't repeat the vault's slow KDF. The probe output
//! only ever exists in zeroised memory; it is never written to disk.
//! @see docs/specs/110-kdbx-storage/spec.md [FR-1]
//! @see docs/specs/110-kdbx-storage/design.md [DES-OVR]

use std::collections::BTreeMap;
use std::fmt;

use keepass::config::KdfConfig;
use keepass::{Database, DatabaseKey, DatabaseVersion};
use zeroize::Zeroizing;

/// Whether the vault may be saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preservation {
    /// Saving keeps everything. `added` lists harmless defaults the writer will add.
    Writable { added: Vec<PreservationIssue> },
    /// Saving would lose or change data, or the format can't be written.
    ReadOnly { issues: Vec<PreservationIssue> },
}

impl Preservation {
    pub fn is_writable(&self) -> bool {
        matches!(self, Preservation::Writable { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreservationIssueKind {
    /// The file format version can't be written by this app.
    UnsupportedVersion,
    /// An element or attribute would be dropped.
    Missing,
    /// A value would change.
    Changed,
    /// Groups or entries would be reordered.
    Reordered,
    /// The writer adds an element the original didn't have (not blocking).
    Added,
    /// The library's own model doesn't survive a save and reload.
    ModelMismatch,
    /// The probe itself failed.
    ProbeFailed,
}

/// One preservation finding. `location` is a structural path (element names, group/entry
/// UUIDs and field names). It never contains field values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreservationIssue {
    pub kind: PreservationIssueKind,
    pub location: String,
}

impl fmt::Display for PreservationIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use PreservationIssueKind::{
            Added, Changed, Missing, ModelMismatch, ProbeFailed, Reordered, UnsupportedVersion,
        };
        let what = match self.kind {
            UnsupportedVersion => "file format can't be written",
            Missing => "would be dropped",
            Changed => "would change",
            Reordered => "order would change",
            Added => "would be added",
            ModelMismatch => "library model doesn't round-trip",
            ProbeFailed => "save check couldn't run",
        };
        write!(f, "{} — {what}", self.location)
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
/// Run the preservation check for a freshly unlocked, unmodified vault.
pub(crate) fn check(original: &[u8], key: &dyn Fn() -> DatabaseKey, db: &Database) -> Preservation {
    check_with(original, key, db, false)
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
/// Run the preservation check for a KDBX 3 vault that has been upgraded in memory (`db` is
/// already KDBX 4, `original` is the KDBX 3 file). Identical to [`check`] except for the one
/// structural difference between the formats that is safe to accept; see [`FORMAT_ONLY`].
pub(crate) fn check_upgrade(original: &[u8], key: &dyn Fn() -> DatabaseKey, db: &Database) -> Preservation {
    check_with(original, key, db, true)
}

fn check_with(original: &[u8], key: &dyn Fn() -> DatabaseKey, db: &Database, upgrading: bool) -> Preservation {
    if !matches!(db.config.version, DatabaseVersion::KDB4(_)) {
        return Preservation::ReadOnly {
            issues: vec![PreservationIssue {
                kind: PreservationIssueKind::UnsupportedVersion,
                location: format!("{} (only KDBX 4.x can be saved)", db.config.version),
            }],
        };
    }
    match probe(original, key, db, upgrading) {
        Ok(p) => p,
        Err(reason) => Preservation::ReadOnly {
            issues: vec![PreservationIssue {
                kind: PreservationIssueKind::ProbeFailed,
                location: reason,
            }],
        },
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
fn probe(
    original: &[u8],
    key: &dyn Fn() -> DatabaseKey,
    db: &Database,
    upgrading: bool,
) -> Result<Preservation, String> {
    let original_xml =
        Zeroizing::new(Database::get_xml(&mut &original[..], key()).map_err(|e| format!("decrypt: {e}"))?);

    let mut probe_db = db.clone();
    probe_db.config.kdf_config = KdfConfig::Aes { rounds: 1 };
    let mut written = Zeroizing::new(Vec::new());
    probe_db
        .save(&mut *written, key())
        .map_err(|e| format!("serialise: {e}"))?;
    let rewritten_xml =
        Zeroizing::new(Database::get_xml(&mut &written[..], key()).map_err(|e| format!("re-read: {e}"))?);
    let reloaded = Database::parse(&written, key()).map_err(|e| format!("re-parse: {e}"))?;

    let mut issues = if upgrading {
        compare_xml_with(&original_xml, &rewritten_xml, values_equal_across_formats)?
    } else {
        compare_xml(&original_xml, &rewritten_xml)?
    };
    if upgrading {
        // Safe only because the model comparison below (and `Vault::save`'s read-back) still
        // proves every attachment's bytes, name and protection flag survive.
        issues.retain(|i| !is_format_only(i));
    }
    if reloaded != probe_db {
        issues.push(PreservationIssue {
            kind: PreservationIssueKind::ModelMismatch,
            location: "vault model".into(),
        });
    }

    let (added, blocking): (Vec<_>, Vec<_>) = issues.into_iter().partition(|i| i.kind == PreservationIssueKind::Added);
    Ok(if blocking.is_empty() {
        Preservation::Writable { added }
    } else {
        Preservation::ReadOnly { issues: blocking }
    })
}

/// Elements whose content is writer metadata, not vault data.
const IGNORED: &[&str] = &[
    "KeePassFile/Meta/Generator",  // name of the program that wrote the file
    "KeePassFile/Meta/HeaderHash", // KDBX 3 integrity hash, recomputed on every write
];

/// The one subtree allowed to disappear when a KDBX 3 vault is upgraded to KDBX 4.
///
/// KDBX 3 keeps attachment bytes in the inner XML under `Meta/Binaries`, and entries point at
/// them with `Ref` ids. KDBX 4 moves the bytes to the binary pool in the file's inner header,
/// so the writer never emits `Meta/Binaries`. Nothing is lost: the `keepass` crate loads both
/// layouts into the same attachment model, and the model comparison in [`probe`] proves each
/// attachment's content and flags are identical after the rewrite. Every other element,
/// attribute or value that the rewrite would drop, change or reorder still blocks the
/// upgrade, as it would block a save. (`Meta/HeaderHash`, the other KDBX 3-only element, is
/// already in [`IGNORED`].) The only other representation change, timestamp encoding, is
/// handled by [`values_equal_across_formats`], which still requires the same instant.
const FORMAT_ONLY: &str = "KeePassFile/Meta/Binaries";

fn is_format_only(issue: &PreservationIssue) -> bool {
    issue.kind == PreservationIssueKind::Missing
        && (issue.location == FORMAT_ONLY || issue.location.starts_with("KeePassFile/Meta/Binaries/"))
}

/// Canonical, order-insensitive view of the inner XML plus the order of groups and entries.
#[derive(Default)]
struct Canon {
    leaves: BTreeMap<String, String>,
    orders: BTreeMap<String, Vec<String>>,
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
/// Compare two inner XML documents. Exposed to the crate for unit tests.
pub(crate) fn compare_xml(original: &[u8], rewritten: &[u8]) -> Result<Vec<PreservationIssue>, String> {
    compare_xml_with(original, rewritten, values_equal)
}

fn compare_xml_with(
    original: &[u8],
    rewritten: &[u8],
    equal: fn(&str, &str) -> bool,
) -> Result<Vec<PreservationIssue>, String> {
    let a = canonicalize(original)?;
    let b = canonicalize(rewritten)?;
    let mut issues = Vec::new();
    let issue = |kind, location: &str| PreservationIssue {
        kind,
        location: location.to_string(),
    };

    for (path, value) in &a.leaves {
        match b.leaves.get(path) {
            None => issues.push(issue(PreservationIssueKind::Missing, path)),
            Some(other) if !equal(value, other) => issues.push(issue(PreservationIssueKind::Changed, path)),
            Some(_) => {}
        }
    }
    for path in b.leaves.keys().filter(|p| !a.leaves.contains_key(*p)) {
        issues.push(issue(PreservationIssueKind::Added, path));
    }
    for (path, order) in &a.orders {
        if b.orders.get(path) != Some(order) {
            issues.push(issue(PreservationIssueKind::Reordered, path));
        }
    }
    Ok(issues)
}

fn values_equal(a: &str, b: &str) -> bool {
    // KeePass booleans are case-insensitive ("True" / "true").
    a == b || (is_bool(a) && is_bool(b) && a.eq_ignore_ascii_case(b))
}

/// [`values_equal`], plus the second KDBX 3 / KDBX 4 difference: how timestamps are written.
/// KDBX 3 writes ISO 8601 text (`2024-05-01T10:00:00Z`); KDBX 4 writes the seconds since
/// 0001-01-01 UTC as a little-endian 64-bit integer, base64 encoded. Two values are equal
/// only if they decode to the same second; anything that doesn't parse as both stays unequal.
fn values_equal_across_formats(a: &str, b: &str) -> bool {
    values_equal(a, b) || matches!((iso_seconds(a), kdbx4_seconds(b)), (Some(x), Some(y)) if x == y)
}

/// Seconds between 0001-01-01 and 1970-01-01 UTC.
const UNIX_EPOCH_OFFSET: i64 = 62_135_596_800;

fn iso_seconds(text: &str) -> Option<i64> {
    let parsed = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%SZ").ok()?;
    Some(parsed.and_utc().timestamp() + UNIX_EPOCH_OFFSET)
}

fn kdbx4_seconds(text: &str) -> Option<i64> {
    let bytes = data_encoding::BASE64.decode(text.as_bytes()).ok()?;
    Some(i64::from_le_bytes(bytes.try_into().ok()?))
}

fn is_bool(v: &str) -> bool {
    v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("false")
}

fn canonicalize(xml: &[u8]) -> Result<Canon, String> {
    let text = std::str::from_utf8(xml).map_err(|_| "inner XML is not UTF-8".to_string())?;
    let doc = roxmltree::Document::parse(text).map_err(|e| format!("inner XML: {e}"))?;
    let mut canon = Canon::default();
    let root = doc.root_element();
    walk(root, root.tag_name().name().to_string(), &mut canon);
    Ok(canon)
}

fn child_text<'a>(node: roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
        .map(|c| c.text().unwrap_or(""))
}

/// Stable identity of a child element among its siblings.
fn segment(node: roxmltree::Node<'_, '_>, parent: roxmltree::Node<'_, '_>) -> String {
    let name = node.tag_name().name();
    let in_history = parent.tag_name().name() == "History";
    let same_name_index = || {
        node.prev_siblings()
            .filter(|s| s.is_element() && s.tag_name().name() == name)
            .count()
    };
    match name {
        "Entry" if in_history => format!("History#{}", same_name_index()),
        "Group" | "Entry" | "DeletedObject" | "Icon" => match child_text(node, "UUID") {
            Some(uuid) => format!("{name}[{uuid}]"),
            None => format!("{name}#{}", same_name_index()),
        },
        "String" | "Binary" | "Item" if child_text(node, "Key").is_some() => {
            format!("{name}[{}]", child_text(node, "Key").unwrap_or_default())
        }
        "Binary" => format!("Binary#{}", node.attribute("ID").unwrap_or("?")),
        _ => {
            let total = parent
                .children()
                .filter(|s| s.is_element() && s.tag_name().name() == name)
                .count();
            if total > 1 {
                format!("{name}#{}", same_name_index())
            } else {
                name.to_string()
            }
        }
    }
}

fn walk(node: roxmltree::Node<'_, '_>, path: String, canon: &mut Canon) {
    if IGNORED.contains(&path.as_str()) {
        return;
    }
    let protected = node
        .attribute("Protected")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"));
    for attr in node.attributes() {
        let value = match attr.name() {
            // Inner-header binary pool index; content is compared through the model.
            "Ref" => "*".to_string(),
            _ => attr.value().to_string(),
        };
        canon.leaves.insert(format!("{path}@{}", attr.name()), value);
    }

    let children: Vec<_> = node.children().filter(roxmltree::Node::is_element).collect();
    if children.is_empty() {
        let text = node.text().unwrap_or("");
        let text = match node.tag_name().name() {
            "Tags" => normalize_tags(text),
            "EnableAutoType" | "EnableSearching"
                if node.parent_element().is_some_and(|parent| parent.has_tag_name("Group")) =>
            {
                // The KDBX reader accepts these aliases for enabled, disabled and inherited.
                match text {
                    "1" => "True".into(),
                    "0" => "False".into(),
                    value if value.trim().is_empty() || value.eq_ignore_ascii_case("null") => "null".into(),
                    value => value.into(),
                }
            }
            _ => text.to_string(),
        };
        if protected {
            // Stream-encrypted with a per-save key: compare presence only.
            canon.leaves.insert(path, "<protected>".into());
        } else if !text.is_empty() || node.attributes().len() > 0 {
            canon.leaves.insert(path, text);
        }
        // An empty element with no attributes is equivalent to an absent one.
        return;
    }

    // KeePass keeps a group's entries and its subgroups in two separate ordered lists, and
    // writers differ in which list they write first. Compare each list's order on its own.
    let mut entry_order = Vec::new();
    let mut group_order = Vec::new();
    let in_history = node.tag_name().name() == "History";
    for child in children {
        let seg = segment(child, node);
        match child.tag_name().name() {
            "Entry" if !in_history => entry_order.push(seg.clone()),
            "Group" => group_order.push(seg.clone()),
            _ => {}
        }
        walk(child, format!("{path}/{seg}"), canon);
    }
    if entry_order.len() > 1 {
        canon.orders.insert(format!("{path} (entry order)"), entry_order);
    }
    if group_order.len() > 1 {
        canon.orders.insert(format!("{path} (subgroup order)"), group_order);
    }
}

/// KeePassXC and the `keepass` crate both split tags on `,`, `;` and tab and trim them, but
/// write different delimiters (KeePassXC `,`, the crate `;`). Compare the tag list itself.
fn normalize_tags(raw: &str) -> String {
    raw.split([',', ';', '\t'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\u{1f}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(a: &str, b: &str) -> Vec<(PreservationIssueKind, String)> {
        compare_xml(a.as_bytes(), b.as_bytes())
            .expect("valid xml")
            .into_iter()
            .map(|i| (i.kind, i.location))
            .collect()
    }

    const BASE: &str = r#"<KeePassFile><Meta><Generator>A</Generator></Meta><Root><Group><UUID>g1</UUID>
        <Entry><UUID>e1</UUID><String><Key>Title</Key><Value>One</Value></String>
          <String><Key>Password</Key><Value Protected="True">xx</Value></String></Entry>
        <Entry><UUID>e2</UUID><Tags/></Entry></Group></Root></KeePassFile>"#;

    #[test]
    fn identical_documents_have_no_issues() {
        assert!(kinds(BASE, BASE).is_empty());
    }

    #[test]
    fn generator_and_protected_ciphertext_are_ignored() {
        let b = BASE
            .replace("<Generator>A</Generator>", "<Generator>B</Generator>")
            .replace(">xx<", ">yy<");
        assert!(kinds(BASE, &b).is_empty());
    }

    #[test]
    fn dropped_unknown_element_is_missing() {
        let a = BASE.replace("<Tags/>", "<FutureField>keep me</FutureField>");
        let found = kinds(&a, BASE);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, PreservationIssueKind::Missing);
        assert!(found[0].1.ends_with("Entry[e2]/FutureField"), "{found:?}");
    }

    #[test]
    fn changed_value_and_lost_protection_are_detected() {
        let b = BASE.replace(">One<", ">Two<").replace(r#" Protected="True""#, "");
        let found: Vec<_> = kinds(BASE, &b).into_iter().map(|(k, _)| k).collect();
        assert!(found.contains(&PreservationIssueKind::Changed));
        assert!(found.contains(&PreservationIssueKind::Missing)); // the Protected attribute
    }

    #[test]
    fn group_autotype_and_search_settings_compare_by_value() {
        let original = r#"<KeePassFile><Root><Group><UUID>g</UUID>
            <EnableAutoType>Null</EnableAutoType><EnableSearching>0</EnableSearching>
            <String><Key>Custom</Key><Value>Null</Value></String>
            </Group></Root></KeePassFile>"#;
        let serialized = original
            .replace(">Null</EnableAutoType>", ">null</EnableAutoType>")
            .replace(">0</EnableSearching>", ">False</EnableSearching>");
        assert!(kinds(original, &serialized).is_empty());

        let changed = serialized
            .replace(">null</EnableAutoType>", ">True</EnableAutoType>")
            .replace(">False</EnableSearching>", ">1</EnableSearching>")
            .replace(">Null</Value>", ">null</Value>");
        let issues = kinds(original, &changed);
        assert_eq!(issues.len(), 3);
        assert!(issues.iter().all(|(kind, _)| *kind == PreservationIssueKind::Changed));
    }

    #[test]
    fn reordered_entries_are_detected() {
        let a = BASE;
        let b = r#"<KeePassFile><Meta/><Root><Group><UUID>g1</UUID>
        <Entry><UUID>e2</UUID></Entry>
        <Entry><UUID>e1</UUID><String><Key>Title</Key><Value>One</Value></String>
          <String><Key>Password</Key><Value Protected="True">zz</Value></String></Entry></Group></Root></KeePassFile>"#;
        let found: Vec<_> = kinds(a, b).into_iter().map(|(k, _)| k).collect();
        assert_eq!(found, vec![PreservationIssueKind::Reordered]);
    }

    #[test]
    fn tag_delimiters_and_entry_group_interleaving_are_equivalent() {
        let a = r#"<KeePassFile><Root><Group><UUID>g</UUID>
            <Entry><UUID>e1</UUID><Tags>login,sample</Tags></Entry><Entry><UUID>e2</UUID></Entry>
            <Group><UUID>s1</UUID></Group><Group><UUID>s2</UUID></Group></Group></Root></KeePassFile>"#;
        let b = r#"<KeePassFile><Root><Group><UUID>g</UUID>
            <Group><UUID>s1</UUID></Group><Group><UUID>s2</UUID></Group>
            <Entry><UUID>e1</UUID><Tags>login;sample</Tags></Entry><Entry><UUID>e2</UUID></Entry></Group></Root></KeePassFile>"#;
        assert!(kinds(a, b).is_empty());
        // A different tag is still a change.
        let c = b.replace("login;sample", "login;other");
        assert_eq!(kinds(a, &c)[0].0, PreservationIssueKind::Changed);
    }

    #[test]
    fn added_defaults_and_bool_case_do_not_block() {
        let a = r#"<KeePassFile><Root><Group><UUID>g</UUID><IsExpanded>True</IsExpanded></Group></Root></KeePassFile>"#;
        let b = r#"<KeePassFile><Root><Group><UUID>g</UUID><IsExpanded>true</IsExpanded><UsageCount>0</UsageCount></Group></Root></KeePassFile>"#;
        assert_eq!(
            kinds(a, b),
            vec![(
                PreservationIssueKind::Added,
                "KeePassFile/Root/Group[g]/UsageCount".to_string()
            )]
        );
    }

    #[test]
    fn only_the_kdbx3_binary_pool_counts_as_format_only() {
        let a = r#"<KeePassFile><Meta><Binaries><Binary ID="0">AAAA</Binary></Binaries></Meta><Root><Group><UUID>g</UUID>
            <Entry><UUID>e</UUID><Binary><Key>f.txt</Key><Value Ref="0"/></Binary></Entry></Group></Root></KeePassFile>"#;
        let b = r#"<KeePassFile><Meta/><Root><Group><UUID>g</UUID>
            <Entry><UUID>e</UUID><Binary><Key>f.txt</Key><Value Ref="0"/></Binary></Entry></Group></Root></KeePassFile>"#;
        let found = compare_xml(a.as_bytes(), b.as_bytes()).expect("valid xml");
        assert!(!found.is_empty() && found.iter().all(is_format_only), "{found:?}");

        // Losing an entry's attachment reference or any other element is still a blocker.
        let c = b.replace(r#"<Binary><Key>f.txt</Key><Value Ref="0"/></Binary>"#, "");
        let found = compare_xml(a.as_bytes(), c.as_bytes()).expect("valid xml");
        assert!(found.iter().any(|i| !is_format_only(i)), "{found:?}");
    }

    #[test]
    fn timestamps_match_across_kdbx3_text_and_kdbx4_binary_only_for_the_same_instant() {
        // 2024-05-01T10:00:00Z is 63849814800 s after 0001-01-01; base64 of that as little-endian i64.
        let iso = "2024-05-01T10:00:00Z";
        let secs: i64 = chrono::NaiveDateTime::parse_from_str(iso, "%Y-%m-%dT%H:%M:%SZ")
            .expect("parse")
            .and_utc()
            .timestamp()
            + UNIX_EPOCH_OFFSET;
        let binary = data_encoding::BASE64.encode(&secs.to_le_bytes());
        let other = data_encoding::BASE64.encode(&(secs + 1).to_le_bytes());
        assert!(values_equal_across_formats(iso, &binary));
        assert!(!values_equal_across_formats(iso, &other));
        assert!(!values_equal_across_formats(iso, "not a time"));
        assert!(!values_equal_across_formats("Title", "Other"));
        // Outside an upgrade the two spellings are different values.
        assert!(!values_equal(iso, &binary));
    }
}
