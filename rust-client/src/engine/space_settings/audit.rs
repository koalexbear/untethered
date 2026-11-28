//! Moderation history, bans and join links (ROADMAP C3), read from the
//! homeserver for Server Settings' Audit Log, Bans and Invites tabs
//! (audit.rs).
//!
//! - **The log** is the space's and its channels' history: each room's
//!   timeline (`/messages`, newest first) filtered to the state events a
//!   moderator changes. State events are never encrypted, so it reads the
//!   same in encrypted rooms, and an action taken in Element shows as one
//!   taken here. What changed comes from each event's `prev_content`.
//! - **Bans and invites** are the rooms' `m.room.member` events with that
//!   membership (`/members`), with who sent them and why.
//! - **Addresses** are the space's published aliases (`m.room.canonical_alias`)
//!   and this homeserver's directory entries for it (`/aliases`). Matrix has
//!   no links that expire or run out: an address works until it's removed,
//!   and removing it from the directory is what stops its link resolving.
use super::BANNER;
use crate::{
    engine::{Failure, messaging::room, state::moderate},
    moderation::Action as Moderation,
    permissions::{POWER, level},
    roles::Perm,
};
use futures_util::{StreamExt, stream};
use matrix_sdk::{
    Client,
    ruma::{
        RoomAliasId, RoomId, UInt,
        api::{
            client::{
                alias::{create_alias, delete_alias},
                filter::RoomEventFilter,
                membership::get_member_events,
                message::get_message_events,
                room::aliases,
            },
            error::ErrorKind,
        },
        events::room::member::MembershipState,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const CANONICAL: &str = "m.room.canonical_alias";
const JOIN_RULES: &str = "m.room.join_rules";
/// The state events the log reads.
pub const LOGGED: [&str; 10] = [
    "m.room.create",
    "m.room.member",
    POWER,
    "m.room.name",
    "m.room.topic",
    "m.room.avatar",
    BANNER,
    "m.space.child",
    CANONICAL,
    JOIN_RULES,
];
/// Events asked for at once, and pages read for one request until it has
/// [`ENOUGH`] entries: joins and leaves are logged events too, and most
/// of them aren't entries.
const PAGE: u32 = 100;
const PAGES: usize = 3;
const ENOUGH: usize = 25;
/// Rooms read at once.
const AT_ONCE: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// The next older page of each room's log, from where its last one
    /// ended (None: the newest), as [`Reply::Log`].
    Log {
        rooms: Vec<(String, Option<String>)>,
    },
    /// The rooms' bans and pending invites, and the space's addresses, as
    /// [`Reply::Roster`].
    Roster { space: String, rooms: Vec<String> },
    /// Unban `user` in each room, as [`Reply::Members`].
    Unban {
        rooms: Vec<String>,
        user: String,
        reason: String,
    },
    /// Revoke `user`'s invite to each room: a kick, as Element does it.
    Uninvite {
        rooms: Vec<String>,
        user: String,
        reason: String,
    },
    /// Change the space's addresses; what they are then as
    /// [`Reply::Addresses`].
    Address { space: String, edit: AddressEdit },
}

/// A change to a space's addresses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AddressEdit {
    /// Make the address in this homeserver's directory and publish it: the
    /// main address if there's none, another one otherwise.
    Add(String),
    /// Unpublish it and, if it's this homeserver's, delete it from the
    /// directory, so its link stops resolving.
    Remove(String),
    /// Make a published address the main one.
    Main(String),
}

impl AddressEdit {
    pub fn alias(&self) -> &str {
        match self {
            Self::Add(a) | Self::Remove(a) | Self::Main(a) => a,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Reply {
    /// Each room's page, or why it couldn't be read.
    Log(Vec<(String, Result<Page, Failure>)>),
    Roster(Roster),
    /// Each room's answer to an unban or a revoked invite.
    Members(Vec<(String, Result<(), Failure>)>),
    Addresses(Addresses),
}

/// One room's page of the log.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub entries: Vec<Entry>,
    /// Where the next older page starts; None once the room's first event
    /// has been read.
    pub next: Option<String>,
    /// The oldest event the page read, entry or not: the room's log is
    /// complete from here to the present.
    pub oldest: Option<i64>,
}

/// Something a moderator did: who, where and when.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub room: String,
    pub event: String,
    pub sender: String,
    /// When, in milliseconds since the epoch (`origin_server_ts`).
    pub ts: i64,
    /// The first event of its kind in the room (no `prev_content`), as
    /// creating a room sends its first settings.
    #[serde(default)]
    pub initial: bool,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Action {
    /// The room was created (`m.room.create`).
    Created,
    /// A membership someone else changed: `name` is the member's display
    /// name as the event has it.
    Member {
        change: Membership,
        user: String,
        name: String,
        reason: String,
    },
    /// The power levels changed; None where the event doesn't say what
    /// they were (no `prev_content`).
    Power(Option<PowerDiff>),
    /// Renamed; empty removes the name.
    Name {
        from: String,
        to: String,
    },
    Topic {
        to: String,
    },
    /// The icon (`m.room.avatar`) or our banner, set or removed.
    Picture {
        banner: bool,
        removed: bool,
    },
    /// A channel added to or removed from the space (`m.space.child`).
    Channel {
        child: String,
        added: bool,
    },
    /// Published addresses changed (`m.room.canonical_alias`).
    Addresses {
        added: Vec<String>,
        removed: Vec<String>,
        /// The main address now, where it changed.
        main: Option<String>,
        main_changed: bool,
    },
    /// Who may join (`m.room.join_rules`).
    JoinRule {
        rule: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Membership {
    Kick,
    Ban,
    Unban,
    Invite,
    /// An invite revoked.
    Uninvite,
}

/// What a power levels change changed, as levels the App names (roles.rs).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerDiff {
    /// Members whose level changed: (user, before, after).
    pub users: Vec<(String, i64, i64)>,
    /// What everyone had before and has after (`users_default`).
    pub defaults: (i64, i64),
    /// Permissions whose level changed: (perm, before, after).
    pub perms: Vec<(Perm, Option<i64>, Option<i64>)>,
    /// Something else changed, which no permission here names.
    pub other: bool,
}

impl PowerDiff {
    pub fn is_empty(&self) -> bool {
        self.users.is_empty()
            && self.defaults.0 == self.defaults.1
            && self.perms.is_empty()
            && !self.other
    }
}

/// A space's bans, pending invites and addresses.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Roster {
    pub members: Vec<Listed>,
    pub addresses: Addresses,
    /// Rooms whose members couldn't be read.
    pub failed: Vec<String>,
}

/// A ban or an invite in one room.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    pub room: String,
    pub user: String,
    /// Their display name as the event has it; empty without one.
    pub name: String,
    /// Banned, or else invited.
    pub banned: bool,
    pub sender: String,
    pub reason: String,
    pub ts: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Addresses {
    /// The main published address (`alias`).
    pub main: Option<String>,
    /// The other published addresses (`alt_aliases`).
    pub alt: Vec<String>,
    /// This homeserver's directory entries for the space, published or
    /// not.
    pub local: Vec<String>,
    /// `m.room.join_rules`' rule: public, invite, knock, restricted…
    pub join_rule: String,
}

impl Addresses {
    /// Every address, the main one first, each once.
    pub fn all(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for a in self.main.iter().chain(&self.alt).chain(&self.local) {
            if !out.contains(&a.as_str()) {
                out.push(a);
            }
        }
        out
    }
    pub fn published(&self, alias: &str) -> bool {
        self.main.as_deref() == Some(alias) || self.alt.iter().any(|a| a == alias)
    }
}

pub async fn run(client: &Client, request: Request) -> Result<Reply, Failure> {
    match request {
        Request::Log { rooms } => {
            let pages = stream::iter(rooms)
                .map(|(room, from)| async move {
                    let page = page(client, &room, from).await;
                    (room, page)
                })
                .buffered(AT_ONCE)
                .collect()
                .await;
            Ok(Reply::Log(pages))
        }
        Request::Roster { space, rooms } => {
            let addresses = addresses(client, &space).await?;
            let lists: Vec<(String, Result<Vec<Listed>, Failure>)> = stream::iter(rooms)
                .map(|room| async move {
                    let mut out = Vec::new();
                    for membership in [MembershipState::Ban, MembershipState::Invite] {
                        match members(client, &room, membership).await {
                            Ok(list) => out.extend(list),
                            Err(e) => return (room, Err(e)),
                        }
                    }
                    (room, Ok(out))
                })
                .buffered(AT_ONCE)
                .collect()
                .await;
            let mut roster = Roster {
                addresses,
                ..Default::default()
            };
            for (room, list) in lists {
                match list {
                    Ok(list) => roster.members.extend(list),
                    Err(_) => roster.failed.push(room),
                }
            }
            Ok(Reply::Roster(roster))
        }
        Request::Unban {
            rooms,
            user,
            reason,
        } => Ok(Reply::Members(
            members_change(client, rooms, &user, Moderation::Unban, &reason).await,
        )),
        Request::Uninvite {
            rooms,
            user,
            reason,
        } => Ok(Reply::Members(
            members_change(client, rooms, &user, Moderation::Kick, &reason).await,
        )),
        Request::Address { space, edit } => {
            edit_address(client, &space, &edit).await?;
            addresses(client, &space).await.map(Reply::Addresses)
        }
    }
}

async fn members_change(
    client: &Client,
    rooms: Vec<String>,
    user: &str,
    action: Moderation,
    reason: &str,
) -> Vec<(String, Result<(), Failure>)> {
    let mut out = Vec::with_capacity(rooms.len());
    for room in rooms {
        let result = moderate(client, &room, user, action, reason).await;
        out.push((room, result));
    }
    out
}

/// A failed read: refused, or no answer.
fn read_failure(e: &matrix_sdk::HttpError) -> Failure {
    if e.client_api_error_kind().is_some() {
        Failure::Forbidden
    } else {
        Failure::Unreachable
    }
}

/// A failed write: refused, or no answer.
fn write_failure(e: &matrix_sdk::HttpError) -> Failure {
    if e.client_api_error_kind().is_some() {
        Failure::Failed
    } else {
        Failure::Unreachable
    }
}

fn filter() -> RoomEventFilter {
    let mut filter = RoomEventFilter::default();
    filter.types = Some(LOGGED.iter().map(|t| (*t).to_owned()).collect());
    filter
}

/// A room's log from `from` back, a page or a few.
async fn page(client: &Client, room: &str, from: Option<String>) -> Result<Page, Failure> {
    let id = RoomId::parse(room).map_err(|_| Failure::Unavailable)?;
    let mut out = Page {
        next: from,
        ..Default::default()
    };
    for read in 0..PAGES {
        if read > 0 && out.next.is_none() {
            break;
        }
        let mut request = get_message_events::v3::Request::backward(id.clone());
        request.from = out.next.take();
        request.limit = UInt::from(PAGE);
        request.filter = filter();
        let response = client.send(request).await.map_err(|e| read_failure(&e))?;
        for raw in &response.chunk {
            let Ok(e) = raw.deserialize_as::<Value>() else {
                continue;
            };
            if let Some(ts) = e["origin_server_ts"].as_i64() {
                out.oldest = Some(out.oldest.map_or(ts, |o| o.min(ts)));
            }
            out.entries.extend(entry(room, &e));
        }
        out.next = response.end.filter(|_| !response.chunk.is_empty());
        if out.entries.len() >= ENOUGH {
            break;
        }
    }
    Ok(out)
}

/// The log entry a timeline event makes, if it's one.
pub fn entry(room: &str, e: &Value) -> Option<Entry> {
    let kind = e["type"].as_str()?;
    let key = e["state_key"].as_str()?;
    let sender = e["sender"].as_str()?;
    let event = e["event_id"].as_str()?;
    let ts = e["origin_server_ts"].as_i64().unwrap_or_default();
    let content = &e["content"];
    let prev = Some(&e["unsigned"]["prev_content"]).filter(|p| p.is_object());
    let text = |v: &Value, field: &str| v[field].as_str().unwrap_or_default().to_owned();
    let action = match (kind, key) {
        ("m.room.create", "") => Action::Created,
        ("m.room.member", user) => {
            let now = content["membership"].as_str()?;
            let before = prev.and_then(|p| p["membership"].as_str());
            let change = match now {
                _ if before == Some(now) => return None,
                "ban" => Membership::Ban,
                "invite" => Membership::Invite,
                "leave" if sender != user => match before {
                    Some("ban") => Membership::Unban,
                    Some("invite") => Membership::Uninvite,
                    _ => Membership::Kick,
                },
                _ => return None,
            };
            let name = Some(text(content, "displayname"))
                .filter(|n| !n.is_empty())
                .or_else(|| prev.map(|p| text(p, "displayname")))
                .unwrap_or_default();
            Action::Member {
                change,
                user: user.to_owned(),
                name,
                reason: text(content, "reason").trim().to_owned(),
            }
        }
        (POWER, "") => match prev {
            Some(before) => {
                let diff = power_diff(before, content);
                if diff.is_empty() {
                    return None;
                }
                Action::Power(Some(diff))
            }
            None => Action::Power(None),
        },
        ("m.room.name", "") => {
            let to = text(content, "name");
            let from = prev.map(|p| text(p, "name")).unwrap_or_default();
            if prev.is_some() && from == to {
                return None;
            }
            Action::Name { from, to }
        }
        ("m.room.topic", "") => {
            let to = text(content, "topic");
            if prev.is_some_and(|p| text(p, "topic") == to) {
                return None;
            }
            Action::Topic { to }
        }
        ("m.room.avatar" | BANNER, "") => {
            let url = |v: &Value| text(v, "url");
            if prev.is_some_and(|p| url(p) == url(content)) {
                return None;
            }
            Action::Picture {
                banner: kind == BANNER,
                removed: url(content).is_empty(),
            }
        }
        ("m.space.child", child) => {
            let linked = |v: &Value| v["via"].as_array().is_some_and(|via| !via.is_empty());
            let added = linked(content);
            // An edge that only changed its order or `suggested` isn't a
            // channel coming or going.
            if prev.is_some_and(|p| linked(p) == added) {
                return None;
            }
            Action::Channel {
                child: child.to_owned(),
                added,
            }
        }
        (CANONICAL, "") => {
            let set = |v: Option<&Value>| -> Vec<String> {
                v.into_iter()
                    .flat_map(|v| {
                        v["alias"].as_str().into_iter().chain(
                            v["alt_aliases"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_str),
                        )
                    })
                    .map(str::to_owned)
                    .collect()
            };
            let (before, after) = (set(prev), set(Some(content)));
            let added: Vec<String> = after
                .iter()
                .filter(|a| !before.contains(a))
                .cloned()
                .collect();
            let removed: Vec<String> = before
                .iter()
                .filter(|a| !after.contains(a))
                .cloned()
                .collect();
            let main = content["alias"].as_str().map(str::to_owned);
            let main_changed = prev.and_then(|p| p["alias"].as_str()) != main.as_deref();
            if added.is_empty() && removed.is_empty() && !main_changed {
                return None;
            }
            Action::Addresses {
                added,
                removed,
                main,
                main_changed,
            }
        }
        (JOIN_RULES, "") => {
            let rule = text(content, "join_rule");
            if rule.is_empty() || prev.is_some_and(|p| text(p, "join_rule") == rule) {
                return None;
            }
            Action::JoinRule { rule }
        }
        _ => return None,
    };
    Some(Entry {
        room: room.to_owned(),
        event: event.to_owned(),
        sender: sender.to_owned(),
        ts,
        initial: prev.is_none(),
        action,
    })
}

/// What changed between two power levels documents.
pub fn power_diff(before: &Value, after: &Value) -> PowerDiff {
    let everyone = |c: &Value| level(c, "users_default", 0).unwrap_or_default();
    let defaults = (everyone(before), everyone(after));
    let mut ids: Vec<&str> = [before, after]
        .iter()
        .filter_map(|c| c["users"].as_object())
        .flat_map(|users| users.keys().map(String::as_str))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let users = ids
        .into_iter()
        .filter_map(|user| {
            let was = level(&before["users"], user, defaults.0)?;
            let is = level(&after["users"], user, defaults.1)?;
            (was != is).then(|| (user.to_owned(), was, is))
        })
        .collect();
    let perms: Vec<_> = Perm::ALL
        .into_iter()
        .filter_map(|p| {
            let (was, is) = (p.level(before), p.level(after));
            (was != is).then_some((p, was, is))
        })
        .collect();
    // Anything else: compare what's left without the members.
    let rest = |c: &Value| {
        let mut c = c.clone();
        if let Some(o) = c.as_object_mut() {
            o.remove("users");
            o.remove("users_default");
        }
        c
    };
    let other = perms.is_empty() && rest(before) != rest(after);
    PowerDiff {
        users,
        defaults,
        perms,
        other,
    }
}

/// A room's members with one membership (`/members`).
async fn members(
    client: &Client,
    room: &str,
    membership: MembershipState,
) -> Result<Vec<Listed>, Failure> {
    let id = RoomId::parse(room).map_err(|_| Failure::Unavailable)?;
    let mut request = get_member_events::v3::Request::new(id);
    let banned = membership == MembershipState::Ban;
    request.membership = Some(membership);
    let response = client.send(request).await.map_err(|e| read_failure(&e))?;
    Ok(response
        .chunk
        .iter()
        .filter_map(|raw| listed(room, &raw.deserialize_as::<Value>().ok()?, banned))
        .collect())
}

/// A ban or invite from its member event.
pub fn listed(room: &str, e: &Value, banned: bool) -> Option<Listed> {
    let content = &e["content"];
    let wanted = if banned { "ban" } else { "invite" };
    if content["membership"] != wanted {
        return None;
    }
    let text = |v: &Value, field: &str| v[field].as_str().unwrap_or_default().trim().to_owned();
    // A ban carries no name: the membership it replaced may.
    let name = Some(text(content, "displayname"))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| text(&e["unsigned"]["prev_content"], "displayname"));
    Some(Listed {
        room: room.to_owned(),
        user: e["state_key"].as_str()?.to_owned(),
        name,
        banned,
        sender: e["sender"].as_str()?.to_owned(),
        reason: text(content, "reason"),
        ts: e["origin_server_ts"].as_i64().unwrap_or_default(),
    })
}

/// The space's addresses and who may join.
async fn addresses(client: &Client, space: &str) -> Result<Addresses, Failure> {
    let target = room(client, space)?;
    let canonical = super::state(client, &target, CANONICAL, "").await?;
    let rule = super::state(client, &target, JOIN_RULES, "")
        .await
        .ok()
        .flatten();
    // Only this homeserver's entries; an older homeserver may not list
    // them, which leaves the published ones.
    let local = client
        .send(aliases::v3::Request::new(target.room_id().to_owned()))
        .await
        .map(|r| r.aliases.iter().map(ToString::to_string).collect())
        .unwrap_or_default();
    Ok(read_addresses(canonical.as_ref(), local, rule.as_ref()))
}

pub fn read_addresses(
    canonical: Option<&Value>,
    mut local: Vec<String>,
    rule: Option<&Value>,
) -> Addresses {
    let main = canonical
        .and_then(|c| c["alias"].as_str())
        .map(str::to_owned);
    let alt = canonical
        .and_then(|c| c["alt_aliases"].as_array())
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|a| Some(*a) != main.as_deref())
        .map(str::to_owned)
        .collect();
    local.sort();
    Addresses {
        main,
        alt,
        local,
        join_rule: rule
            .and_then(|r| r["join_rule"].as_str())
            .unwrap_or_default()
            .to_owned(),
    }
}

/// The canonical alias event with `edit` made; unknown fields stay.
pub fn publish(content: Option<Value>, edit: &AddressEdit) -> Value {
    let mut out = content
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let main = out["alias"].as_str().map(str::to_owned);
    let mut alt: Vec<String> = out["alt_aliases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let alias = edit.alias().to_owned();
    let main = match edit {
        AddressEdit::Add(_) => match main {
            None => {
                alt.retain(|a| *a != alias);
                Some(alias)
            }
            Some(main) => {
                if main != alias && !alt.contains(&alias) {
                    alt.push(alias);
                }
                Some(main)
            }
        },
        AddressEdit::Remove(_) => {
            alt.retain(|a| *a != alias);
            main.filter(|m| *m != alias)
        }
        AddressEdit::Main(_) => {
            alt.retain(|a| *a != alias);
            if let Some(old) = main.filter(|m| *m != alias) {
                alt.insert(0, old);
            }
            Some(alias)
        }
    };
    let o = out.as_object_mut().expect("an object");
    match main {
        Some(main) => o.insert("alias".into(), main.into()),
        None => o.remove("alias"),
    };
    if alt.is_empty() {
        o.remove("alt_aliases");
    } else {
        o.insert("alt_aliases".into(), alt.into());
    }
    out
}

async fn edit_address(client: &Client, space: &str, edit: &AddressEdit) -> Result<(), Failure> {
    let target = room(client, space)?;
    let alias = RoomAliasId::parse(edit.alias()).map_err(|_| Failure::Failed)?;
    let ours = client
        .user_id()
        .is_some_and(|me| me.server_name() == alias.server_name());
    if let AddressEdit::Add(_) = edit {
        if !ours {
            return Err(Failure::Failed);
        }
        client
            .send(create_alias::v3::Request::new(
                alias.clone(),
                target.room_id().to_owned(),
            ))
            .await
            .map_err(|e| write_failure(&e))?;
    }
    let current = super::state(client, &target, CANONICAL, "").await?;
    let content = publish(current.clone(), edit);
    let unchanged = current
        .as_ref()
        .map_or(content == json!({}), |c| *c == content);
    if !unchanged && let Err(e) = target.send_state_event_raw(CANONICAL, "", content).await {
        if let AddressEdit::Add(_) = edit {
            // Leave nothing half made: an address that couldn't be
            // published goes again.
            let _ = client.send(delete_alias::v3::Request::new(alias)).await;
        }
        return Err(super::super::messaging::http(&e));
    }
    if let AddressEdit::Remove(_) = edit
        && ours
    {
        match client.send(delete_alias::v3::Request::new(alias)).await {
            Ok(_) => {}
            // Published but never in the directory, or already deleted.
            Err(e) if e.client_api_error_kind() == Some(&ErrorKind::NotFound) => {}
            Err(e) => return Err(write_failure(&e)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: &str, key: &str, sender: &str, content: Value, prev: Option<Value>) -> Value {
        let mut e = json!({"type": kind, "state_key": key, "sender": sender,
            "event_id": "$e", "origin_server_ts": 1_700_000_000_000_i64, "content": content});
        if let Some(prev) = prev {
            e["unsigned"]["prev_content"] = prev;
        }
        e
    }

    fn member(change: Membership) -> impl Fn(Option<Entry>) {
        move |e| match e.map(|e| e.action) {
            Some(Action::Member { change: c, .. }) => assert_eq!(c, change),
            other => panic!("{other:?} isn't {change:?}"),
        }
    }

    #[test]
    fn memberships_others_change_are_entries_with_their_reasons() {
        let kick = event(
            "m.room.member",
            "@bob:h",
            "@mod:h",
            json!({"membership": "leave", "reason": " spam "}),
            Some(json!({"membership": "join", "displayname": "Bob"})),
        );
        let Some(Entry {
            action:
                Action::Member {
                    change,
                    user,
                    name,
                    reason,
                },
            sender,
            room,
            ts,
            ..
        }) = entry("!r:h", &kick)
        else {
            panic!("no kick");
        };
        assert_eq!(
            (change, user.as_str(), name.as_str(), reason.as_str()),
            (Membership::Kick, "@bob:h", "Bob", "spam")
        );
        assert_eq!((sender.as_str(), room.as_str()), ("@mod:h", "!r:h"));
        assert_eq!(ts, 1_700_000_000_000);
        let m = |content: Value, prev: Option<Value>, sender: &str| {
            entry(
                "!r:h",
                &event("m.room.member", "@bob:h", sender, content, prev),
            )
        };
        member(Membership::Ban)(m(
            json!({"membership": "ban", "reason": "r"}),
            Some(json!({"membership": "join"})),
            "@mod:h",
        ));
        member(Membership::Unban)(m(
            json!({"membership": "leave"}),
            Some(json!({"membership": "ban"})),
            "@mod:h",
        ));
        member(Membership::Invite)(m(json!({"membership": "invite"}), None, "@mod:h"));
        member(Membership::Uninvite)(m(
            json!({"membership": "leave"}),
            Some(json!({"membership": "invite"})),
            "@mod:h",
        ));
        // Without prev_content a leave someone else sent reads as a kick.
        member(Membership::Kick)(m(json!({"membership": "leave"}), None, "@mod:h"));
        // Joining, leaving and profile changes aren't moderation.
        assert!(m(json!({"membership": "join"}), None, "@bob:h").is_none());
        assert!(m(json!({"membership": "leave"}), None, "@bob:h").is_none());
        assert!(
            m(
                json!({"membership": "join", "displayname": "B"}),
                Some(json!({"membership": "join"})),
                "@bob:h"
            )
            .is_none()
        );
    }

    #[test]
    fn power_changes_name_members_and_permissions() {
        let before = json!({"users": {"@a:h": 100, "@b:h": 50, "@c:h": 0},
            "users_default": 0, "kick": 50, "ban": 50, "events": {"m.room.name": 50}});
        let after = json!({"users": {"@a:h": 100, "@b:h": 0, "@d:h": 50},
            "users_default": 0, "kick": 25, "ban": 50, "events": {"m.room.name": 50}});
        let diff = power_diff(&before, &after);
        assert_eq!(
            diff.users,
            [("@b:h".to_owned(), 50, 0), ("@d:h".to_owned(), 0, 50)]
        );
        assert_eq!(diff.perms, [(Perm::Kick, Some(50), Some(25))]);
        assert!(!diff.other);
        // A field no permission names still counts.
        let notify = json!({"users_default": 0, "notifications": {"room": 50}});
        let louder = json!({"users_default": 0, "notifications": {"room": 0}});
        assert!(power_diff(&notify, &louder).other);
        // The same levels written again aren't an entry.
        let same = event(POWER, "", "@a:h", before.clone(), Some(before));
        assert!(entry("!r:h", &same).is_none());
    }

    #[test]
    fn settings_and_channels_are_entries_when_they_change() {
        let renamed = event(
            "m.room.name",
            "",
            "@a:h",
            json!({"name": "New"}),
            Some(json!({"name": "Old"})),
        );
        assert_eq!(
            entry("!r:h", &renamed).unwrap().action,
            Action::Name {
                from: "Old".into(),
                to: "New".into()
            }
        );
        let banner = event(
            BANNER,
            "",
            "@a:h",
            json!({}),
            Some(json!({"url": "mxc://h/b"})),
        );
        assert_eq!(
            entry("!r:h", &banner).unwrap().action,
            Action::Picture {
                banner: true,
                removed: true
            }
        );
        let child = |content: Value, prev: Option<Value>| {
            entry(
                "!s:h",
                &event("m.space.child", "!c:h", "@a:h", content, prev),
            )
            .map(|e| e.action)
        };
        let via = json!({"via": ["h"]});
        assert_eq!(
            child(via.clone(), None),
            Some(Action::Channel {
                child: "!c:h".into(),
                added: true
            })
        );
        assert_eq!(
            child(json!({}), Some(via.clone())),
            Some(Action::Channel {
                child: "!c:h".into(),
                added: false
            })
        );
        // Reordering (N5) keeps the channel: no entry.
        assert_eq!(child(json!({"via": ["h"], "order": "b"}), Some(via)), None);
        let aliases = event(
            CANONICAL,
            "",
            "@a:h",
            json!({"alias": "#new:h", "alt_aliases": ["#old:h"]}),
            Some(json!({"alias": "#old:h", "alt_aliases": ["#gone:h"]})),
        );
        assert_eq!(
            entry("!s:h", &aliases).unwrap().action,
            Action::Addresses {
                added: vec!["#new:h".into()],
                removed: vec!["#gone:h".into()],
                main: Some("#new:h".into()),
                main_changed: true
            }
        );
        assert!(
            entry(
                "!r:h",
                &event("m.room.message", "", "@a:h", json!({}), None)
            )
            .is_none()
        );
        // A message has no state key.
        let mut message = event("m.room.member", "", "@a:h", json!({}), None);
        message.as_object_mut().unwrap().remove("state_key");
        assert!(entry("!r:h", &message).is_none());
    }

    #[test]
    fn publishing_keeps_one_main_address_and_unknown_fields() {
        let add = |c: Option<Value>, a: &str| publish(c, &AddressEdit::Add(a.into()));
        assert_eq!(add(None, "#a:h"), json!({"alias": "#a:h"}));
        let two = add(Some(json!({"alias": "#a:h", "x.keep": 1})), "#b:h");
        assert_eq!(
            two,
            json!({"alias": "#a:h", "alt_aliases": ["#b:h"], "x.keep": 1})
        );
        assert_eq!(add(Some(two.clone()), "#b:h"), two);
        let main = publish(Some(two.clone()), &AddressEdit::Main("#b:h".into()));
        assert_eq!(
            main,
            json!({"alias": "#b:h", "alt_aliases": ["#a:h"], "x.keep": 1})
        );
        let removed = publish(Some(two), &AddressEdit::Remove("#a:h".into()));
        assert_eq!(removed, json!({"alt_aliases": ["#b:h"], "x.keep": 1}));
        let none = publish(Some(removed), &AddressEdit::Remove("#b:h".into()));
        assert_eq!(none, json!({"x.keep": 1}));
    }

    #[test]
    fn addresses_list_the_main_one_first_and_each_once() {
        let a = read_addresses(
            Some(&json!({"alias": "#a:h", "alt_aliases": ["#a:h", "#b:o"]})),
            vec!["#c:h".into(), "#a:h".into()],
            Some(&json!({"join_rule": "public"})),
        );
        assert_eq!(a.all(), ["#a:h", "#b:o", "#c:h"]);
        assert!(a.published("#b:o") && !a.published("#c:h"));
        assert_eq!(a.join_rule, "public");
        let bans = listed(
            "!r:h",
            &json!({"state_key": "@x:h", "sender": "@mod:h", "origin_server_ts": 5,
                "content": {"membership": "ban", "reason": "spam"},
                "unsigned": {"prev_content": {"membership": "join", "displayname": "Ex"}}}),
            true,
        )
        .unwrap();
        assert_eq!(
            (
                bans.user.as_str(),
                bans.name.as_str(),
                bans.sender.as_str(),
                bans.reason.as_str()
            ),
            ("@x:h", "Ex", "@mod:h", "spam")
        );
        assert!(
            listed(
                "!r:h",
                &json!({"state_key": "@x:h", "sender": "@x:h", "content": {"membership": "join"}}),
                true
            )
            .is_none()
        );
    }
}
