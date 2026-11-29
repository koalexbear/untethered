//! Polls (MSC3381, ROADMAP M9) on the matrix-sdk engine: what the poll
//! card shows and the events that start, vote in, edit and end a poll.
//!
//! New polls go out under the unstable names (`org.matrix.msc3381.poll.*`),
//! as Element sends them, and the SDK's timeline reads those. It doesn't
//! read the stable `m.poll.*` names at all, so their events come into the
//! timeline through [`event_filter`] as items of no particular kind, and
//! [`Stable`] tallies them from their raw events. A vote, an edit or an end
//! goes out under the names of the poll it's for.
use super::{Failure, rt};
use matrix_sdk::{
    room::edit::EditedContent,
    ruma::{
        EventId, MilliSecondsSinceUnixEpoch, OwnedEventId, OwnedUserId, TransactionId, UInt,
        UserId,
        api::client::{context::get_context, filter::RoomEventFilter},
        events::{
            AnyMessageLikeEventContent, AnySyncMessageLikeEvent, AnySyncTimelineEvent,
            MessageLikeEventType, SyncMessageLikeEvent,
            message::TextContentBlock,
            poll::{
                PollResponseData, compile_poll_results,
                end::{PollEndEventContent, PollResultsContentBlock},
                response::PollResponseEventContent,
                start::{
                    PollAnswer, PollAnswers, PollContentBlock, PollKind, PollStartEventContent,
                    PollStartEventContentWithoutRelation,
                },
                unstable_end::UnstablePollEndEventContent,
                unstable_response::UnstablePollResponseEventContent,
                unstable_start::{
                    NewUnstablePollStartEventContent, UnstablePollAnswer, UnstablePollAnswers,
                    UnstablePollStartContentBlock, UnstablePollStartEventContent,
                },
            },
            relation::{RelationType, Replacement},
            room::{
                message::Relation,
                power_levels::{RoomPowerLevels, RoomPowerLevelsSource, SyncRoomPowerLevelsEvent},
            },
        },
        room_version_rules::RoomVersionRules,
        serde::Raw,
    },
};
use matrix_sdk_ui::timeline::{
    EventTimelineItem, MsgLikeKind, PollState, TimelineItemContent, default_event_filter,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};

/// The most answers a poll may have (MSC3381).
pub const MAX_ANSWERS: usize = 20;

/// A poll as its card shows it.
#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Poll {
    pub question: String,
    pub answers: Vec<Answer>,
    /// How many answers one person may pick: 1 for a single choice.
    pub max_selections: u64,
    /// Results show while it's open (`m.disclosed`); otherwise only once it
    /// has ended.
    pub disclosed: bool,
    pub ended: bool,
    pub edited: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Answer {
    pub id: String,
    pub text: String,
    /// Who picked it, in no particular order.
    pub voters: Vec<String>,
}

/// A poll to start, from the Create Poll dialog, or what an edit makes of
/// one.
#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Draft {
    pub question: String,
    pub answers: Vec<String>,
    /// Anyone may pick several answers, up to all of them.
    pub multiple: bool,
    /// Voters see the results as soon as they've voted, rather than when the
    /// poll ends.
    pub disclosed: bool,
}

/// The names a poll's events go under.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Names {
    /// `org.matrix.msc3381.poll.*`, as Element sends them.
    Unstable,
    /// `m.poll.*`.
    Stable,
}

impl Names {
    /// The names of the poll a timeline item shows, if it is one.
    pub(super) fn of(content: &TimelineItemContent) -> Option<Names> {
        let TimelineItemContent::MsgLike(content) = content else {
            return None;
        };
        match &content.kind {
            MsgLikeKind::Poll(_) => Some(Names::Unstable),
            MsgLikeKind::Other(other) if *other.event_type() == MessageLikeEventType::PollStart => {
                Some(Names::Stable)
            }
            _ => None,
        }
    }
}

impl Poll {
    pub(super) fn read(state: &PollState) -> Self {
        let results = state.results();
        Poll {
            question: results.question,
            answers: results
                .answers
                .into_iter()
                .map(|a| Answer {
                    voters: results
                        .votes
                        .get(&a.id)
                        .map(|users| users.iter().map(ToString::to_string).collect())
                        .unwrap_or_default(),
                    id: a.id,
                    text: a.text,
                })
                .collect(),
            max_selections: results.max_selections.max(1),
            disclosed: results.kind == PollKind::Disclosed,
            ended: results.end_time.is_some(),
            edited: results.has_been_edited,
        }
    }

    /// The answers `user` picked, by ID.
    pub fn picked(&self, user: &str) -> Vec<String> {
        self.answers
            .iter()
            .filter(|a| a.voters.iter().any(|v| v == user))
            .map(|a| a.id.clone())
            .collect()
    }

    /// How many people voted.
    pub fn voters(&self) -> usize {
        let mut all: Vec<&str> = self
            .answers
            .iter()
            .flat_map(|a| a.voters.iter().map(String::as_str))
            .collect();
        all.sort_unstable();
        all.dedup();
        all.len()
    }

    /// The answers with the most votes, none if nobody voted.
    pub fn leaders(&self) -> Vec<&Answer> {
        let most = self.answers.iter().map(|a| a.voters.len()).max();
        match most {
            None | Some(0) => Vec::new(),
            Some(most) => self
                .answers
                .iter()
                .filter(|a| a.voters.len() == most)
                .collect(),
        }
    }

    /// The text an end event carries for clients without polls, as
    /// Element words it.
    fn end_text(&self) -> String {
        match self.leaders().as_slice() {
            [] => "The poll has ended. No votes were cast.".to_owned(),
            leaders => format!(
                "The poll has ended. Top answer: {}",
                leaders
                    .iter()
                    .map(|a| a.text.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

impl Draft {
    /// The question and answers with surrounding space trimmed and empty
    /// answers dropped; why it can't be sent otherwise.
    pub fn tidy(&self) -> Result<Draft, &'static str> {
        let question = self.question.trim().to_owned();
        let answers: Vec<String> = self
            .answers
            .iter()
            .map(|a| a.trim().to_owned())
            .filter(|a| !a.is_empty())
            .collect();
        if question.is_empty() {
            return Err("Ask a question.");
        }
        if answers.len() < 2 {
            return Err("Add at least two answers.");
        }
        if answers.len() > MAX_ANSWERS {
            return Err("A poll can have at most 20 answers.");
        }
        Ok(Draft {
            question,
            answers,
            ..*self
        })
    }

    /// The tidied answers with their IDs. One the poll had `before` keeps
    /// its ID, so a vote that crosses an edit still counts; a new one gets
    /// a fresh ID.
    fn answers(&self, before: &[Answer]) -> Vec<(String, String)> {
        let mut free: Vec<&Answer> = before.iter().collect();
        self.answers
            .iter()
            .map(|text| {
                let id = match free.iter().position(|a| &a.text == text) {
                    Some(at) => free.remove(at).id.clone(),
                    None => TransactionId::new().to_string(),
                };
                (id, text.clone())
            })
            .collect()
    }

    /// The text clients without polls show: the question and the answers
    /// numbered, as Element writes it.
    fn fallback(&self) -> String {
        std::iter::once(self.question.clone())
            .chain(
                self.answers
                    .iter()
                    .enumerate()
                    .map(|(i, a)| format!("{}. {a}", i + 1)),
            )
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn kind(&self) -> PollKind {
        if self.disclosed {
            PollKind::Disclosed
        } else {
            PollKind::Undisclosed
        }
    }

    fn max_selections(&self) -> UInt {
        let most = if self.multiple { self.answers.len() } else { 1 };
        UInt::from(most as u32)
    }

    /// The poll under the unstable names.
    fn unstable(&self, before: &[Answer]) -> Result<UnstablePollStartContentBlock, Failure> {
        let answers: Vec<UnstablePollAnswer> = self
            .answers(before)
            .into_iter()
            .map(|(id, text)| UnstablePollAnswer::new(id, text))
            .collect();
        let answers = UnstablePollAnswers::try_from(answers).map_err(|_| Failure::Failed)?;
        let mut block = UnstablePollStartContentBlock::new(self.question.clone(), answers);
        block.kind = self.kind();
        block.max_selections = self.max_selections();
        Ok(block)
    }

    /// The poll under the stable names.
    fn stable(&self, before: &[Answer]) -> Result<PollContentBlock, Failure> {
        let answers: Vec<PollAnswer> = self
            .answers(before)
            .into_iter()
            .map(|(id, text)| PollAnswer::new(id, TextContentBlock::plain(text)))
            .collect();
        let answers = PollAnswers::try_from(answers).map_err(|_| Failure::Failed)?;
        let mut block = PollContentBlock::new(TextContentBlock::plain(&self.question), answers);
        block.kind = self.kind();
        block.max_selections = self.max_selections();
        Ok(block)
    }

    /// The start event, as Element sends it, with its fallback text.
    pub(super) fn content(&self) -> Result<AnyMessageLikeEventContent, Failure> {
        let draft = self.tidy().map_err(|_| Failure::Failed)?;
        Ok(
            UnstablePollStartEventContent::New(NewUnstablePollStartEventContent::plain_text(
                draft.fallback(),
                draft.unstable(&[])?,
            ))
            .into(),
        )
    }

    /// An edit of a poll under the unstable names that had the answers
    /// `before`. The SDK sends what Element does: only `m.new_content` and
    /// the relation, so a client without edits shows no second poll.
    pub(super) fn unstable_edit(&self, before: &[Answer]) -> Result<EditedContent, Failure> {
        let draft = self.tidy().map_err(|_| Failure::Failed)?;
        Ok(EditedContent::PollStart {
            fallback_text: draft.fallback(),
            new_content: draft.unstable(before)?,
        })
    }

    /// An edit of the poll at `poll` under the stable names, ruma's way:
    /// the new poll in `m.new_content`, and beside it the fallback a
    /// message's edit carries, its text starred.
    pub(super) fn stable_edit(
        &self,
        poll: OwnedEventId,
        before: &[Answer],
    ) -> Result<AnyMessageLikeEventContent, Failure> {
        let draft = self.tidy().map_err(|_| Failure::Failed)?;
        let block = draft.stable(before)?;
        let fallback = draft.fallback();
        let new = PollStartEventContent::with_plain_text(fallback.clone(), block.clone());
        let mut content = PollStartEventContent::with_plain_text(format!("* {fallback}"), block);
        content.relates_to = Some(Relation::Replacement(Replacement::new(poll, new.into())));
        Ok(content.into())
    }
}

/// A vote: `answers` replaces whatever the sender picked before; none
/// takes the vote back.
pub(super) fn response(
    names: Names,
    poll: OwnedEventId,
    answers: Vec<String>,
) -> AnyMessageLikeEventContent {
    match names {
        Names::Unstable => UnstablePollResponseEventContent::new(answers, poll).into(),
        Names::Stable => PollResponseEventContent::new(answers.into(), poll).into(),
    }
}

/// Ending a poll, with its result in the fallback text. The stable end
/// also carries the counts (`m.poll.results`).
pub(super) fn end(names: Names, id: OwnedEventId, poll: &Poll) -> AnyMessageLikeEventContent {
    match names {
        Names::Unstable => UnstablePollEndEventContent::new(poll.end_text(), id).into(),
        Names::Stable => {
            let mut end = PollEndEventContent::with_plain_text(poll.end_text(), id);
            end.poll_results = Some(PollResultsContentBlock::from_iter(poll.answers.iter().map(
                |a| {
                    let count = UInt::try_from(a.voters.len()).unwrap_or(UInt::MAX);
                    (a.id.clone(), count)
                },
            )));
            end.into()
        }
    }
}

fn is_stable(kind: &MessageLikeEventType) -> bool {
    matches!(
        kind,
        MessageLikeEventType::PollStart
            | MessageLikeEventType::PollResponse
            | MessageLikeEventType::PollEnd
    )
}

/// The SDK's own filter, also letting in the stable poll events, which it
/// otherwise drops: [`Stable`] reads them from the timeline's items.
pub(super) fn event_filter(event: &AnySyncTimelineEvent, rules: &RoomVersionRules) -> bool {
    default_event_filter(event, rules)
        || matches!(event, AnySyncTimelineEvent::MessageLike(e) if is_stable(&e.event_type()))
}

/// The polls under the stable names among a timeline's items, tallied as
/// MSC3381 says, and the votes, ends and edits that only count towards
/// them.
#[derive(Default)]
pub(super) struct Stable {
    polls: HashMap<OwnedEventId, Poll>,
    hidden: HashSet<OwnedEventId>,
}

/// A non-creator can end a poll only if they could redact others' events
/// **at the end event**. Resolve those rare events off the timeline's render
/// path, once per event per open room, one request at a time.
pub(super) struct EndPermissions {
    checks: Arc<Mutex<HashMap<OwnedEventId, Permission>>>,
    requests: async_channel::Sender<(OwnedEventId, OwnedUserId)>,
    task: rt::JoinHandle<()>,
}

enum Permission {
    Pending,
    Known(bool),
    RetryAfter(rt::Instant),
}

impl EndPermissions {
    pub(super) fn new(room: matrix_sdk::Room, refresh: Arc<tokio::sync::Notify>) -> Self {
        let (requests, queue) = async_channel::unbounded::<(OwnedEventId, OwnedUserId)>();
        let checks = Arc::new(Mutex::new(HashMap::new()));
        let results = checks.clone();
        let task = rt::spawn(async move {
            while let Ok((id, sender)) = queue.recv().await {
                let allowed = can_end_at(&room, &id, &sender).await;
                let result = match allowed {
                    Some(value) => Permission::Known(value),
                    None => Permission::RetryAfter(rt::Instant::now() + Duration::from_secs(30)),
                };
                results.lock().unwrap().insert(id, result);
                if allowed == Some(true) {
                    refresh.notify_one();
                }
            }
        });
        Self {
            checks,
            requests,
            task,
        }
    }

    fn allows(&self, id: &EventId, sender: &UserId) -> bool {
        let mut checks = self.checks.lock().unwrap();
        match checks.get(id) {
            Some(Permission::Known(value)) => return *value,
            Some(Permission::Pending) => return false,
            Some(Permission::RetryAfter(at)) if rt::Instant::now() < *at => return false,
            _ => {}
        }
        checks.insert(id.to_owned(), Permission::Pending);
        let _ = self.requests.try_send((id.to_owned(), sender.to_owned()));
        false
    }
}

impl Drop for EndPermissions {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn can_end_at(room: &matrix_sdk::Room, id: &EventId, sender: &UserId) -> Option<bool> {
    let rules = room.version()?.rules()?;
    let creators = room.creators()?;
    // /context gives state at the last event returned. With no surrounding
    // events that is the end itself, even after a later promotion or demotion.
    let mut req = get_context::v3::Request::new(room.room_id().to_owned(), id.to_owned());
    req.limit = UInt::from(0u8);
    req.filter = RoomEventFilter::with_lazy_loading();
    req.filter.types = Some(vec!["m.room.power_levels".into(), "m.room.create".into()]);
    let context = room
        .client()
        .send(req)
        .with_request_config(matrix_sdk::config::RequestConfig::short_retry())
        .await
        .ok()?;
    let mut has_create = false;
    for raw in context.state {
        if raw.get_field::<&str>("state_key").ok().flatten() != Some("") {
            continue;
        }
        match raw.get_field::<&str>("type").ok().flatten() {
            Some("m.room.power_levels") => {
                let event: SyncRoomPowerLevelsEvent = raw.deserialize_as_unchecked().ok()?;
                return Some(
                    event
                        .power_levels(&rules.authorization, creators)
                        .user_can_redact_event_of_other(sender),
                );
            }
            Some("m.room.create") => has_create = true,
            _ => {}
        }
    }
    // A room can have no power-level event. Use its version's defaults only
    // with a state snapshot, not when the server returned no state at all.
    has_create.then(|| {
        RoomPowerLevels::new(RoomPowerLevelsSource::None, &rules.authorization, creators)
            .user_can_redact_event_of_other(sender)
    })
}

/// A stable poll event, read from its item's raw event.
struct Seen {
    id: OwnedEventId,
    sender: OwnedUserId,
    ts: MilliSecondsSinceUnixEpoch,
    read: Read,
}

enum Read {
    Start(PollContentBlock),
    Edit {
        poll: OwnedEventId,
        new: PollContentBlock,
    },
    Response {
        poll: OwnedEventId,
        selections: Vec<String>,
    },
    End {
        poll: OwnedEventId,
    },
}

impl Read {
    /// The poll this counts towards, unless it starts one.
    fn poll(&self) -> Option<&OwnedEventId> {
        match self {
            Read::Start(_) => None,
            Read::Edit { poll, .. } | Read::Response { poll, .. } | Read::End { poll } => {
                Some(poll)
            }
        }
    }
}

/// An edit with only its new content, as Element sends its unstable ones:
/// ruma's stable type also wants the poll beside it.
#[derive(serde::Deserialize)]
struct BareEdit {
    event_id: OwnedEventId,
    sender: OwnedUserId,
    origin_server_ts: MilliSecondsSinceUnixEpoch,
    content: BareEditContent,
}

#[derive(serde::Deserialize)]
struct BareEditContent {
    #[serde(rename = "m.new_content")]
    new: PollStartEventContentWithoutRelation,
    #[serde(rename = "m.relates_to")]
    relates_to: BareRelation,
}

#[derive(serde::Deserialize)]
struct BareRelation {
    rel_type: RelationType,
    event_id: OwnedEventId,
}

impl Seen {
    fn parse(raw: &Raw<AnySyncTimelineEvent>) -> Option<Seen> {
        let event = match raw.deserialize() {
            Ok(AnySyncTimelineEvent::MessageLike(event)) => event,
            Ok(_) => return None,
            Err(_) => {
                let bare: BareEdit = raw.deserialize_as_unchecked().ok()?;
                if bare.content.relates_to.rel_type != RelationType::Replacement {
                    return None;
                }
                return Some(Seen {
                    id: bare.event_id,
                    sender: bare.sender,
                    ts: bare.origin_server_ts,
                    read: Read::Edit {
                        poll: bare.content.relates_to.event_id,
                        new: bare.content.new.poll,
                    },
                });
            }
        };
        let (id, sender, ts) = (
            event.event_id().to_owned(),
            event.sender().to_owned(),
            event.origin_server_ts(),
        );
        let read = match event {
            AnySyncMessageLikeEvent::PollStart(SyncMessageLikeEvent::Original(e)) => {
                match e.content.relates_to {
                    Some(Relation::Replacement(r)) => Read::Edit {
                        poll: r.event_id,
                        new: r.new_content.poll,
                    },
                    // A poll in a thread or in reply is a poll all the same.
                    _ => Read::Start(e.content.poll),
                }
            }
            AnySyncMessageLikeEvent::PollResponse(SyncMessageLikeEvent::Original(e)) => {
                Read::Response {
                    poll: e.content.relates_to.event_id,
                    selections: e.content.selections.into_iter().collect(),
                }
            }
            AnySyncMessageLikeEvent::PollEnd(SyncMessageLikeEvent::Original(e)) => Read::End {
                poll: e.content.relates_to.event_id,
            },
            _ => return None,
        };
        Some(Seen {
            id,
            sender,
            ts,
            read,
        })
    }
}

/// The text of a text block, as clients without HTML read it.
fn plain(text: &TextContentBlock) -> Option<String> {
    text.find_plain().map(str::to_owned)
}

impl Stable {
    /// The stable polls among a timeline's event items.
    pub(super) fn read<'a>(
        items: impl IntoIterator<Item = &'a EventTimelineItem>,
        permissions: &EndPermissions,
    ) -> Self {
        Self::tally(
            items
                .into_iter()
                .filter(|item| match item.content() {
                    TimelineItemContent::MsgLike(m) => {
                        matches!(&m.kind, MsgLikeKind::Other(o) if is_stable(o.event_type()))
                    }
                    TimelineItemContent::FailedToParseMessageLike { event_type, .. } => {
                        is_stable(event_type)
                    }
                    _ => false,
                })
                .filter_map(|item| Seen::parse(item.original_json()?))
                .collect(),
            |id, sender| permissions.allows(id, sender),
        )
    }

    /// `seen` in timeline order.
    fn tally(seen: Vec<Seen>, moderator_end: impl Fn(&EventId, &UserId) -> bool) -> Self {
        let mut related: HashMap<&OwnedEventId, Vec<&Seen>> = HashMap::new();
        let mut hidden = HashSet::new();
        for s in &seen {
            if let Some(poll) = s.read.poll() {
                hidden.insert(s.id.clone());
                related.entry(poll).or_default().push(s);
            }
        }
        let mut polls = HashMap::new();
        for start in &seen {
            let Read::Start(block) = &start.read else {
                continue;
            };
            let related = related
                .get(&start.id)
                .map(Vec::as_slice)
                .unwrap_or_default();
            // An unauthorized earlier end must not cut off later ballots.
            let end = related
                .iter()
                .filter(|r| {
                    matches!(r.read, Read::End { .. })
                        && (r.sender == start.sender || moderator_end(&r.id, &r.sender))
                })
                .map(|r| r.ts)
                .min();
            // Its creator's latest edit before that, as the SDK takes an
            // unstable poll's edits.
            let edit = related
                .iter()
                .filter(|r| r.sender == start.sender && end.is_none_or(|end| r.ts <= end))
                .filter_map(|r| match &r.read {
                    Read::Edit { new, .. } => Some((r.ts, new)),
                    _ => None,
                })
                .max_by_key(|(ts, _)| *ts)
                .map(|(_, new)| new);
            let block = edit.unwrap_or(block);
            let votes = compile_poll_results(
                block,
                related.iter().filter_map(|r| match &r.read {
                    Read::Response { selections, .. } => Some(PollResponseData {
                        sender: &r.sender,
                        origin_server_ts: r.ts,
                        selections,
                    }),
                    _ => None,
                }),
                end,
            );
            let poll = Poll {
                question: plain(&block.question.text).unwrap_or_default(),
                answers: block
                    .answers
                    .iter()
                    .map(|a| Answer {
                        id: a.id.clone(),
                        text: plain(&a.text).unwrap_or_else(|| a.id.clone()),
                        voters: votes
                            .get(a.id.as_str())
                            .map(|users| users.iter().map(ToString::to_string).collect())
                            .unwrap_or_default(),
                    })
                    .collect(),
                max_selections: u64::from(block.max_selections).max(1),
                disclosed: block.kind == PollKind::Disclosed,
                ended: end.is_some(),
                edited: edit.is_some(),
            };
            polls.insert(start.id.clone(), poll);
        }
        Stable { polls, hidden }
    }

    /// The stable poll the item at `event` starts.
    pub(super) fn poll(&self, event: &matrix_sdk::ruma::EventId) -> Option<&Poll> {
        self.polls.get(event)
    }

    /// The item only counts towards a stable poll: it has no row of its own.
    pub(super) fn hides(&self, item: &EventTimelineItem) -> bool {
        item.event_id().is_some_and(|id| self.hidden.contains(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn poll(votes: &[(&str, &[&str])]) -> Poll {
        Poll {
            question: "Lunch?".into(),
            answers: votes
                .iter()
                .map(|(text, voters)| Answer {
                    id: text.to_lowercase(),
                    text: (*text).into(),
                    voters: voters.iter().map(|v| (*v).into()).collect(),
                })
                .collect(),
            max_selections: 2,
            disclosed: true,
            ended: false,
            edited: false,
        }
    }

    #[test]
    fn counts_people_once_and_finds_the_leaders() {
        let p = poll(&[
            ("Pizza", &["@a:x", "@b:x"]),
            ("Soup", &["@a:x"]),
            ("Tacos", &["@c:x", "@b:x"]),
        ]);
        assert_eq!(p.voters(), 3);
        assert_eq!(p.picked("@b:x"), ["pizza", "tacos"]);
        let leaders: Vec<_> = p.leaders().iter().map(|a| a.text.as_str()).collect();
        assert_eq!(leaders, ["Pizza", "Tacos"]);
        assert_eq!(p.end_text(), "The poll has ended. Top answer: Pizza, Tacos");
        let none = poll(&[("Pizza", &[]), ("Soup", &[])]);
        assert!(none.leaders().is_empty());
        assert_eq!(none.end_text(), "The poll has ended. No votes were cast.");
    }

    fn draft(q: &str, a: &[&str]) -> Draft {
        Draft {
            question: q.into(),
            answers: a.iter().map(|a| (*a).into()).collect(),
            multiple: false,
            disclosed: true,
        }
    }

    #[test]
    fn a_draft_needs_a_question_and_two_answers() {
        assert_eq!(draft("  ", &["a", "b"]).tidy(), Err("Ask a question."));
        assert_eq!(
            draft("Lunch?", &["Pizza", "  ", ""]).tidy(),
            Err("Add at least two answers.")
        );
        let many: Vec<String> = (0..21).map(|i| i.to_string()).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(draft("Lunch?", &many).tidy().is_err());
        let tidy = draft(" Lunch? ", &[" Pizza", "", "Soup "]).tidy().unwrap();
        assert_eq!(tidy.question, "Lunch?");
        assert_eq!(tidy.answers, ["Pizza", "Soup"]);
    }

    #[test]
    fn the_start_event_reads_as_element_sends_it() {
        let draft = Draft {
            question: "Lunch?".into(),
            answers: vec!["Pizza".into(), "Soup".into(), "Tacos".into()],
            multiple: true,
            disclosed: false,
        };
        let content = draft.content().unwrap();
        let json = serde_json::to_value(&content).unwrap();
        let start = &json["org.matrix.msc3381.poll.start"];
        assert_eq!(start["question"]["org.matrix.msc1767.text"], "Lunch?");
        assert_eq!(start["kind"], "org.matrix.msc3381.poll.undisclosed");
        assert_eq!(start["max_selections"], 3);
        let answers = start["answers"].as_array().unwrap();
        assert_eq!(answers.len(), 3);
        assert_eq!(answers[2]["org.matrix.msc1767.text"], "Tacos");
        assert_ne!(answers[0]["id"], answers[1]["id"]);
        assert_eq!(
            json["org.matrix.msc1767.text"],
            "Lunch?\n1. Pizza\n2. Soup\n3. Tacos"
        );
        let single = Draft {
            multiple: false,
            disclosed: true,
            ..draft
        };
        let json = serde_json::to_value(single.content().unwrap()).unwrap();
        let start = &json["org.matrix.msc3381.poll.start"];
        assert_eq!(start["kind"], "org.matrix.msc3381.poll.disclosed");
        assert_eq!(start["max_selections"], 1);
    }

    fn answer(id: &str, text: &str) -> Answer {
        Answer {
            id: id.into(),
            text: text.into(),
            voters: Vec::new(),
        }
    }

    #[test]
    fn an_edit_keeps_the_ids_of_answers_it_keeps() {
        let before = [answer("p", "Pizza"), answer("s", "Soup")];
        let edit = draft("Lunch today?", &["Soup", " Tacos ", "Pizza"]);
        let EditedContent::PollStart {
            fallback_text,
            new_content,
        } = edit.unstable_edit(&before).unwrap()
        else {
            panic!("not a poll edit");
        };
        assert_eq!(fallback_text, "Lunch today?\n1. Soup\n2. Tacos\n3. Pizza");
        assert_eq!(new_content.question.text, "Lunch today?");
        let answers: Vec<(&str, &str)> = new_content
            .answers
            .iter()
            .map(|a| (a.id.as_str(), a.text.as_str()))
            .collect();
        assert_eq!(answers[0], ("s", "Soup"));
        assert_eq!(answers[2], ("p", "Pizza"));
        assert_eq!(answers[1].1, "Tacos");
        assert!(!["p", "s"].contains(&answers[1].0));
        assert_eq!(new_content.max_selections, UInt::from(1u32));
    }

    #[test]
    fn a_stable_edit_replaces_the_poll_with_its_new_content() {
        let before = [answer("p", "Pizza"), answer("s", "Soup")];
        let edit = Draft {
            multiple: true,
            disclosed: false,
            ..draft("Lunch today?", &["Pizza", "Soup", "Tacos"])
        };
        let poll = OwnedEventId::try_from("$poll:x").unwrap();
        let json = serde_json::to_value(edit.stable_edit(poll, &before).unwrap()).unwrap();
        assert_eq!(json["m.relates_to"]["rel_type"], "m.replace");
        assert_eq!(json["m.relates_to"]["event_id"], "$poll:x");
        let new = &json["m.new_content"];
        assert_eq!(
            new["m.text"][0]["body"],
            "Lunch today?\n1. Pizza\n2. Soup\n3. Tacos"
        );
        let block = &new["m.poll"];
        assert_eq!(block["question"]["m.text"][0]["body"], "Lunch today?");
        // ruma leaves out the default kind, m.undisclosed, as MSC3381 allows.
        assert!(block.get("kind").is_none(), "{block}");
        assert_eq!(block["max_selections"], 3);
        assert_eq!(block["answers"][0]["m.id"], "p");
        assert_eq!(block["answers"][1]["m.id"], "s");
        assert_eq!(block["answers"][2]["m.text"][0]["body"], "Tacos");
        // The fallback for clients without edits, starred as a message's.
        assert_eq!(
            json["m.text"][0]["body"],
            "* Lunch today?\n1. Pizza\n2. Soup\n3. Tacos"
        );
    }

    #[test]
    fn votes_and_ends_go_under_the_polls_names() {
        let id = || OwnedEventId::try_from("$poll:x").unwrap();
        let unstable = serde_json::to_value(response(Names::Unstable, id(), vec!["a".into()]));
        let unstable = unstable.unwrap();
        assert_eq!(
            unstable["org.matrix.msc3381.poll.response"]["answers"],
            json!(["a"])
        );
        assert_eq!(unstable["m.relates_to"]["rel_type"], "m.reference");
        let stable = serde_json::to_value(response(Names::Stable, id(), vec!["a".into()])).unwrap();
        assert_eq!(stable["m.selections"], json!(["a"]));
        assert_eq!(stable["m.relates_to"]["rel_type"], "m.reference");
        assert_eq!(stable["m.relates_to"]["event_id"], "$poll:x");

        let p = poll(&[("Pizza", &["@a:x"]), ("Soup", &[])]);
        let unstable = serde_json::to_value(end(Names::Unstable, id(), &p)).unwrap();
        assert_eq!(
            unstable["org.matrix.msc1767.text"],
            "The poll has ended. Top answer: Pizza"
        );
        assert!(unstable.get("org.matrix.msc3381.poll.end").is_some());
        let stable = serde_json::to_value(end(Names::Stable, id(), &p)).unwrap();
        assert_eq!(
            stable["m.text"][0]["body"],
            "The poll has ended. Top answer: Pizza"
        );
        assert_eq!(stable["m.poll.results"], json!({"pizza": 1, "soup": 0}));
        assert_eq!(stable["m.relates_to"]["event_id"], "$poll:x");
    }

    fn event(
        id: &str,
        sender: &str,
        ts: u64,
        kind: &str,
        content: Value,
    ) -> Raw<AnySyncTimelineEvent> {
        Raw::new(&json!({
            "event_id": id,
            "sender": sender,
            "origin_server_ts": ts,
            "type": kind,
            "content": content,
        }))
        .unwrap()
        .cast_unchecked()
    }

    fn start(
        id: &str,
        sender: &str,
        ts: u64,
        question: &str,
        answers: &[(&str, &str)],
    ) -> Raw<AnySyncTimelineEvent> {
        event(
            id,
            sender,
            ts,
            "m.poll.start",
            json!({
                "m.text": [{"body": question}],
                "m.poll": {
                    "kind": "m.disclosed",
                    "max_selections": 1,
                    "question": {"m.text": [{"body": question}]},
                    "answers": answers
                        .iter()
                        .map(|(id, text)| json!({"m.id": id, "m.text": [{"body": text}]}))
                        .collect::<Vec<_>>(),
                },
            }),
        )
    }

    fn vote(
        id: &str,
        sender: &str,
        ts: u64,
        poll: &str,
        picks: &[&str],
    ) -> Raw<AnySyncTimelineEvent> {
        event(
            id,
            sender,
            ts,
            "m.poll.response",
            json!({
                "m.selections": picks,
                "m.relates_to": {"rel_type": "m.reference", "event_id": poll},
            }),
        )
    }

    fn ending(id: &str, sender: &str, ts: u64, poll: &str) -> Raw<AnySyncTimelineEvent> {
        event(
            id,
            sender,
            ts,
            "m.poll.end",
            json!({
                "m.text": [{"body": "The poll has ended."}],
                "m.relates_to": {"rel_type": "m.reference", "event_id": poll},
            }),
        )
    }

    fn tally(raws: &[Raw<AnySyncTimelineEvent>]) -> Stable {
        Stable::tally(raws.iter().filter_map(Seen::parse).collect(), |_, _| false)
    }

    fn eid(id: &str) -> OwnedEventId {
        OwnedEventId::try_from(id).unwrap()
    }

    fn counts(p: &Poll) -> Vec<(&str, usize)> {
        p.answers
            .iter()
            .map(|a| (a.text.as_str(), a.voters.len()))
            .collect()
    }

    #[test]
    fn stable_polls_count_each_persons_latest_vote_until_their_creator_ends_them() {
        let lunch = [("p", "Pizza"), ("s", "Soup")];
        let stable = tally(&[
            start("$poll:x", "@enzo:x", 10, "Lunch?", &lunch),
            vote("$1:x", "@me:x", 20, "$poll:x", &["p"]),
            vote("$2:x", "@enzo:x", 21, "$poll:x", &["s"]),
            // A change of mind counts; a vote for no answer is spoilt.
            vote("$3:x", "@me:x", 22, "$poll:x", &["s"]),
            vote("$4:x", "@ann:x", 23, "$poll:x", &["nope"]),
            // Ann has no moderation permission.
            ending("$5:x", "@ann:x", 24, "$poll:x"),
            vote("$6:x", "@bob:x", 25, "$poll:x", &["p"]),
            ending("$7:x", "@enzo:x", 30, "$poll:x"),
            vote("$8:x", "@cat:x", 31, "$poll:x", &["p"]),
        ]);
        let poll = stable.poll(&eid("$poll:x")).expect("the poll reads");
        assert_eq!(poll.question, "Lunch?");
        assert_eq!(counts(poll), [("Pizza", 1), ("Soup", 2)]);
        assert!(poll.ended && poll.disclosed && !poll.edited);
        assert_eq!(poll.max_selections, 1);
        assert_eq!(poll.picked("@me:x"), ["s"]);
        assert_eq!(poll.picked("@cat:x"), Vec::<String>::new());
        assert_eq!(stable.hidden.len(), 8);
        assert!(!stable.hidden.contains(&eid("$poll:x")));
        // Unended, it takes every latest vote.
        let open = tally(&[
            start("$poll:x", "@enzo:x", 10, "Lunch?", &lunch),
            vote("$1:x", "@me:x", 20, "$poll:x", &["p"]),
        ]);
        assert!(!open.poll(&eid("$poll:x")).unwrap().ended);
        // Votes whose poll isn't loaded still have no rows.
        let orphan = tally(&[vote("$1:x", "@me:x", 20, "$gone:x", &["p"])]);
        assert!(orphan.polls.is_empty() && orphan.hidden.contains(&eid("$1:x")));
    }

    #[test]
    fn stable_poll_closes_at_the_first_authorized_end_even_if_events_arrive_out_of_order() {
        let events = [
            start(
                "$poll:x",
                "@creator:x",
                10,
                "Lunch?",
                &[("p", "Pizza"), ("s", "Soup")],
            ),
            ending("$before-promotion:x", "@mod:x", 12, "$poll:x"),
            vote("$early:x", "@one:x", 15, "$poll:x", &["p"]),
            ending("$creator:x", "@creator:x", 30, "$poll:x"),
            ending("$moderator:x", "@mod:x", 20, "$poll:x"),
            vote("$ontime:x", "@two:x", 20, "$poll:x", &["s"]),
            vote("$late:x", "@three:x", 21, "$poll:x", &["s"]),
        ];
        let stable = Stable::tally(
            events.iter().filter_map(Seen::parse).collect(),
            |id, sender| {
                assert_eq!(sender.as_str(), "@mod:x");
                id.as_str() == "$moderator:x"
            },
        );
        let poll = stable.poll(&eid("$poll:x")).unwrap();
        assert!(poll.ended);
        assert_eq!(counts(poll), [("Pizza", 1), ("Soup", 1)]);
    }

    #[test]
    fn stable_polls_show_their_creators_latest_edit() {
        let new = |question: &str| {
            json!({
                "m.text": [{"body": question}],
                "m.poll": {
                    "question": {"m.text": [{"body": question}]},
                    "answers": [
                        {"m.id": "p", "m.text": [{"body": "Pizza"}]},
                        {"m.id": "t", "m.text": [{"body": "Tacos"}]},
                    ],
                },
            })
        };
        let edit = |id: &str, sender: &str, ts: u64, question: &str| {
            let mut content = new(question);
            content["m.new_content"] = new(question);
            content["m.relates_to"] = json!({"rel_type": "m.replace", "event_id": "$poll:x"});
            event(id, sender, ts, "m.poll.start", content)
        };
        // Element's way for its unstable edits: nothing beside the new content.
        let bare = event(
            "$4:x",
            "@enzo:x",
            14,
            "m.poll.start",
            json!({
                "m.new_content": new("Lunch, finally?"),
                "m.relates_to": {"rel_type": "m.replace", "event_id": "$poll:x"},
            }),
        );
        let lunch = [("p", "Pizza"), ("s", "Soup")];
        let events = [
            start("$poll:x", "@enzo:x", 10, "Lunch?", &lunch),
            edit("$1:x", "@enzo:x", 11, "Lunch today?"),
            // Someone else's edit doesn't count.
            edit("$2:x", "@ann:x", 12, "Dinner?"),
        ];
        let stable = tally(&events);
        let poll = stable.poll(&eid("$poll:x")).unwrap();
        assert_eq!(poll.question, "Lunch today?");
        assert_eq!(counts(poll), [("Pizza", 0), ("Tacos", 0)]);
        assert!(poll.edited);
        assert_eq!(poll.max_selections, 1);
        assert!(!poll.disclosed, "m.undisclosed is the default");
        assert!(stable.hidden.contains(&eid("$1:x")) && stable.hidden.contains(&eid("$2:x")));
        let mut later = events.to_vec();
        later.push(bare.clone());
        assert_eq!(
            tally(&later).poll(&eid("$poll:x")).unwrap().question,
            "Lunch, finally?"
        );
        // Not once it has ended.
        let mut ended = events.to_vec();
        ended.push(ending("$3:x", "@enzo:x", 13, "$poll:x"));
        ended.push(bare);
        let stable = tally(&ended);
        let poll = stable.poll(&eid("$poll:x")).unwrap();
        assert_eq!(poll.question, "Lunch today?");
        assert!(poll.ended && stable.hidden.contains(&eid("$4:x")));
    }

    #[test]
    fn unstable_and_other_events_are_not_stable_polls() {
        let unstable = event(
            "$1:x",
            "@enzo:x",
            10,
            "org.matrix.msc3381.poll.start",
            json!({
                "org.matrix.msc3381.poll.start": {
                    "question": {"org.matrix.msc1767.text": "Lunch?"},
                    "answers": [{"id": "p", "org.matrix.msc1767.text": "Pizza"}],
                },
                "org.matrix.msc1767.text": "Lunch?",
            }),
        );
        let text = event(
            "$2:x",
            "@enzo:x",
            11,
            "m.room.message",
            json!({"msgtype": "m.text", "body": "hi"}),
        );
        let stable = tally(&[unstable, text]);
        assert!(stable.polls.is_empty() && stable.hidden.is_empty());
    }

    #[test]
    fn the_filter_lets_in_stable_polls_and_still_drops_unstable_votes() {
        let rules = RoomVersionRules::V11;
        let pass =
            |raw: Raw<AnySyncTimelineEvent>| event_filter(&raw.deserialize().unwrap(), &rules);
        assert!(pass(start("$1:x", "@a:x", 1, "Lunch?", &[("p", "Pizza")])));
        assert!(pass(vote("$2:x", "@a:x", 2, "$1:x", &["p"])));
        assert!(pass(ending("$3:x", "@a:x", 3, "$1:x")));
        assert!(!pass(event(
            "$4:x",
            "@a:x",
            4,
            "org.matrix.msc3381.poll.response",
            json!({
                "org.matrix.msc3381.poll.response": {"answers": ["p"]},
                "m.relates_to": {"rel_type": "m.reference", "event_id": "$1:x"},
            })
        )));
    }
}
