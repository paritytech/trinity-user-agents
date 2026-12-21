//! The messages of one room whose product keeps them, as an open room screen
//! shows them.
//!
//! The window opens on the newest page. An older page goes before it and a
//! newer page after it. It holds at most [`WindowLimits::window_limit`]
//! messages, so a page at one end drops whole pages at the other end, and the
//! window keeps the request of each dropped page to ask it again when the user
//! comes back. Feed updates change the window in place. Nothing here asks the
//! product or keeps a message after the window goes.

use core::mem;
use std::collections::HashMap;

use truapi::latest::{
	ChatFeedUpdate, ChatMessage, ChatMessageBody, ChatMessageStatus, ChatPageAnchor,
	ChatReactionSummary, ChatUserAction, ProductChatMessagesQueryResponse,
};

/// The participant id of the host's user in a room.
const USER: &str = "user";

/// How large the pages of a window are, and how many messages it holds.
#[derive(Debug, Clone, Copy)]
pub struct WindowLimits {
	/// The messages the host asks for in one page.
	pub page_size: u32,
	/// The most messages the window holds.
	pub window_limit: usize,
	/// The most pages the host asks in a row to close a gap or reach a
	/// message.
	pub page_run_limit: usize,
}

impl WindowLimits {
	/// The limits of a room screen.
	pub const SCREEN: Self = Self { page_size: 50, window_limit: 500, page_run_limit: 1_000 };
}

/// The newest message the user saw in a room on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenMark {
	/// The message.
	pub message_id: String,
	/// Its time, which places it when the window no longer holds it.
	pub timestamp: u64,
}

/// What the host keeps of a room after its screen closes: its newest
/// messages and what the user saw of them. It lives in memory only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowCacheEntry {
	/// The newest messages, oldest first, at most one page.
	pub messages: Vec<ChatMessage>,
	/// The newest message the user saw.
	pub seen: Option<SeenMark>,
	/// The last message the host told the product the user saw.
	pub reported_seen: Option<SeenMark>,
}

impl WindowCacheEntry {
	/// Change the entry as the product's feed update says, as an open window
	/// showing it would change.
	pub fn apply(&mut self, update: ChatFeedUpdate, limits: WindowLimits) {
		let mut window = ProductRoomWindow::restored(limits, self.clone());
		window.has_first_page = true;
		window.apply(update);
		if let Some(entry) = window.cache_entry() {
			*self = entry;
		}
	}
}

/// One message of a window, as the screen shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowMessage {
	/// The message, as the product gave it and later updates changed it.
	pub message: ChatMessage,
	/// A message of another participant the user has not seen: the product
	/// gives it `Delivered` until the user sees it, and the user did not see
	/// it on this device yet.
	pub unread: bool,
}

/// Identity of one optimistic operation in this window, even when the user
/// submits the same value twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowUndo(u64);

#[derive(Debug, Clone)]
struct PendingChange {
	id: WindowUndo,
	message_id: String,
	field: Field,
}

#[derive(Debug, Clone)]
enum Field {
	Edit { body: ChatMessageBody, edited_at: u64 },
	Reaction { emoji: String, placed: bool },
}

impl Field {
	fn apply(&self, message: &mut ChatMessage) {
		match self {
			Self::Edit { body, edited_at } => {
				message.body = body.clone();
				message.edited_at = Some(*edited_at);
			},
			Self::Reaction { emoji, placed } => {
				if *placed {
					let others: Vec<String> = message
						.reactions
						.iter()
						.filter(|reaction| reaction.reacted_by_user && reaction.emoji != *emoji)
						.map(|reaction| reaction.emoji.clone())
						.collect();
					for other in others {
						adjust_reaction(message, &other, USER, false);
					}
				}
				adjust_reaction(message, emoji, USER, *placed);
			},
		}
	}
}

/// One page of the window, with the request that gave it.
#[derive(Debug)]
struct Page {
	/// The request that gave the page. The window asks it again after it
	/// dropped the page.
	anchor: ChatPageAnchor,
	/// The cursor of the page before this one. `None` when the product has no
	/// older message.
	next: Option<String>,
	ids: Vec<String>,
}

/// A run of newer pages that the window asks one after another until they
/// meet the window.
#[derive(Debug)]
pub struct NewerRun {
	request: ChatPageAnchor,
	/// The dropped page the run brings back, and how many pages the window
	/// had dropped at its newer end when the run started. The run is stale
	/// once the newer end of the window moves.
	target: ChatPageAnchor,
	depth: usize,
	/// The run starts at the newest page after the window, so it goes on
	/// until its pages meet the window.
	closes_gap: bool,
	/// The pages, oldest first, with the length of the change log when the
	/// run asked each of them. A page already holds the changes before it.
	pages: Vec<(Page, usize)>,
	messages: Vec<ChatMessage>,
	asked: usize,
	asked_at: usize,
}

impl NewerRun {
	/// The page to ask next.
	pub fn request(&self) -> &ChatPageAnchor {
		&self.request
	}
}

/// What one newer page of a [`NewerRun`] did.
#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub enum NewerStep {
	/// The run ended: the window took this many new messages.
	Added(usize),
	/// The pages do not meet the window yet: ask [`NewerRun::request`].
	AskAgain,
	/// The newer end of the window moved while the run loaded, or more
	/// changes arrived than the window keeps: start a new run.
	Stale,
}

/// Changes since a page was requested, including changes to messages whose
/// first appearance will be in the answer.
#[derive(Debug, Clone)]
enum PageChange {
	Feed(Box<ChatFeedUpdate>),
	Accepted(Box<PendingChange>),
	Seen(SeenMark),
}

#[derive(Debug, Default)]
enum PageQuery {
	#[default]
	Idle,
	Loading(Vec<PageChange>),
	Overflow,
}

impl PageQuery {
	fn record(&mut self, limit: usize, change: impl Fn() -> PageChange) {
		let Self::Loading(changes) = &mut *self else {
			return;
		};
		if changes.len() == limit {
			*self = Self::Overflow;
		} else {
			changes.push(change());
		}
	}

	fn recorded(&self) -> usize {
		match self {
			Self::Loading(changes) => changes.len(),
			Self::Idle | Self::Overflow => 0,
		}
	}
}

/// The messages of one product room that its open screen shows.
#[derive(Debug)]
pub struct ProductRoomWindow {
	limits: WindowLimits,
	pages: Vec<Page>,
	messages: HashMap<String, ChatMessage>,
	/// The cache and feed share the accepted values. Only the open screen
	/// draws pending changes over them, in the order the user made them.
	pending: Vec<PendingChange>,
	next_change: u64,
	/// The pages the window dropped at each end. The last one is next to the
	/// window.
	dropped_older: Vec<ChatPageAnchor>,
	dropped_newer: Vec<ChatPageAnchor>,
	/// The product gave the newest page since the window opened.
	has_first_page: bool,
	/// The changes since each pending query was asked.
	first_page: PageQuery,
	older_page: PageQuery,
	newer_page: PageQuery,
	seen: Option<SeenMark>,
	reported_seen: Option<SeenMark>,
}

impl ProductRoomWindow {
	/// An empty window.
	pub fn new(limits: WindowLimits) -> Self {
		Self {
			limits,
			pages: Vec::new(),
			messages: HashMap::new(),
			pending: Vec::new(),
			next_change: 0,
			dropped_older: Vec::new(),
			dropped_newer: Vec::new(),
			has_first_page: false,
			first_page: PageQuery::Idle,
			older_page: PageQuery::Idle,
			newer_page: PageQuery::Idle,
			seen: None,
			reported_seen: None,
		}
	}

	/// A window that shows `entry` until the product gives the newest page.
	pub fn restored(limits: WindowLimits, entry: WindowCacheEntry) -> Self {
		let mut window = Self::new(limits);
		let ids = entry.messages.iter().map(|message| message.message_id.clone()).collect();
		window.pages = vec![Page { anchor: newest_anchor(), next: None, ids }];
		window.messages = entry
			.messages
			.into_iter()
			.map(|message| (message.message_id.clone(), message))
			.collect();
		window.seen = entry.seen;
		window.reported_seen = entry.reported_seen;
		window
	}

	/// What the host keeps of the room when its screen closes: the newest
	/// page, once the product gave it and while the window shows it.
	pub fn cache_entry(&self) -> Option<WindowCacheEntry> {
		if !self.has_first_page || !self.is_at_newest_end() {
			return None;
		}
		let newest = self.pages.last()?;
		let keep = usize::try_from(self.limits.page_size).expect("a page size fits in usize");
		let skip = newest.ids.len().saturating_sub(keep);
		let messages: Vec<ChatMessage> = newest.ids[skip..]
			.iter()
			.filter_map(|id| self.messages.get(id).cloned())
			.collect();
		Some(WindowCacheEntry {
			messages,
			seen: self.seen.clone(),
			reported_seen: self.reported_seen.clone(),
		})
	}

	/// Start collecting changes for a newest-page query.
	///
	/// Returns `false` when a query is pending. Its answer serves both callers.
	#[must_use]
	pub fn start_first_page(&mut self) -> bool {
		if !matches!(self.first_page, PageQuery::Idle) {
			return false;
		}
		self.first_page = PageQuery::Loading(Vec::new());
		true
	}

	/// Stop collecting changes when a query fails or the screen closes.
	///
	/// The live window stays intact. The next query starts a fresh collection.
	pub fn first_page_failed(&mut self) {
		self.first_page = PageQuery::Idle;
	}

	/// The window asks the newest page again after a failure. The answer
	/// holds every change so far, so the log starts again.
	pub fn ask_first_page(&mut self) {
		if !matches!(self.first_page, PageQuery::Idle) {
			self.first_page = PageQuery::Loading(Vec::new());
		}
	}

	fn record(&mut self, change: impl Fn() -> PageChange) {
		let limit = self.limits.window_limit;
		for query in [&mut self.first_page, &mut self.older_page, &mut self.newer_page] {
			query.record(limit, &change);
		}
	}

	/// Show the newest page with the changes that arrived during its query.
	///
	/// If more than a window of changes arrived, reject the stale page rather
	/// than apply only part of the feed. Loading history marks nothing seen.
	#[must_use]
	pub fn take_first_page(&mut self, page: ProductChatMessagesQueryResponse) -> bool {
		let PageQuery::Loading(changes) = mem::take(&mut self.first_page) else {
			return false;
		};
		self.pages.clear();
		self.messages.clear();
		self.dropped_older.clear();
		self.dropped_newer.clear();
		let ids = self.add(page.messages);
		self.pages
			.push(Page { anchor: newest_anchor(), next: page.next, ids: ids.clone() });
		self.has_first_page = true;
		// A run of newer pages asked before this page ends at a newest page
		// this one replaces.
		self.newer_page = PageQuery::Idle;
		self.catch_up(changes, &mut asked_first(ids));
		self.trim_newest_page();
		true
	}

	/// Whether the window shows the newest messages of the room.
	pub fn is_at_newest_end(&self) -> bool {
		self.dropped_newer.is_empty()
	}

	/// Whether the product gave the newest page since the window opened.
	pub fn has_first_page(&self) -> bool {
		self.has_first_page
	}

	/// The request for the page before the window, or `None` when the room
	/// has no older message or the newest page has not arrived.
	pub fn older_anchor(&self) -> Option<ChatPageAnchor> {
		if let Some(anchor) = self.dropped_older.last() {
			return Some(anchor.clone());
		}
		if !self.has_first_page {
			return None;
		}
		let next = self.pages.first()?.next.clone()?;
		Some(ChatPageAnchor::Before { cursor: Some(next) })
	}

	/// Start collecting changes for the page before the window, and answer
	/// its request, as [`Self::older_anchor`].
	pub fn start_older_page(&mut self) -> Option<ChatPageAnchor> {
		let anchor = self.older_anchor()?;
		self.older_page = PageQuery::Loading(Vec::new());
		Some(anchor)
	}

	/// Stop collecting changes for the page before the window.
	pub fn older_page_failed(&mut self) {
		self.older_page = PageQuery::Idle;
	}

	/// The window asks the page before it again after a failure. The answer
	/// holds every change so far, so the log starts again.
	pub fn ask_older_page(&mut self) {
		self.older_page = PageQuery::Loading(Vec::new());
	}

	/// Whether the older end of the window is still the one `anchor` asks.
	pub fn asks_older_end(&self, anchor: &ChatPageAnchor) -> bool {
		self.older_anchor().as_ref() == Some(anchor)
	}

	/// The product gave the page before the window for `anchor`. Answers how
	/// many messages the window took, with the changes that arrived while it
	/// loaded. `None` when the window moved its older end since, or more
	/// changes arrived than it keeps: ask the older end again.
	pub fn take_older_page(
		&mut self,
		anchor: ChatPageAnchor,
		page: ProductChatMessagesQueryResponse,
	) -> Option<usize> {
		let changes = mem::take(&mut self.older_page);
		if !self.asks_older_end(&anchor) || matches!(changes, PageQuery::Overflow) {
			return None;
		}
		if self.dropped_older.last() == Some(&anchor) {
			self.dropped_older.pop();
		}
		let ids = self.add(page.messages);
		let added = ids.len();
		self.pages.insert(0, Page { anchor, next: page.next, ids: ids.clone() });
		let deleted = self.catch_up_edge(changes, asked_first(ids));
		self.drop_newer_pages();
		Some(added.saturating_sub(deleted))
	}

	/// A run of newer pages, or `None` when the window shows the newest
	/// messages. Collects the changes that arrive until the run ends.
	pub fn newer_run(&mut self) -> Option<NewerRun> {
		let target = self.dropped_newer.last()?.clone();
		let depth = self.dropped_newer.len();
		let closes_gap = target == newest_anchor() && depth == 1;
		self.newer_page = PageQuery::Loading(Vec::new());
		Some(NewerRun {
			request: target.clone(),
			target,
			depth,
			closes_gap,
			pages: Vec::new(),
			messages: Vec::new(),
			asked: 0,
			asked_at: 0,
		})
	}

	/// Stop collecting changes for a run of newer pages.
	pub fn newer_run_failed(&mut self) {
		self.newer_page = PageQuery::Idle;
	}

	/// The window asks the next page of `run`, again after a failure. The
	/// answer holds every change so far.
	pub fn ask_newer_page(&self, run: &mut NewerRun) {
		run.asked_at = self.newer_page.recorded();
	}

	/// Whether `run` still brings back the page after the newer end of the
	/// window, and the window kept every change since it started.
	pub fn continues(&self, run: &NewerRun) -> bool {
		self.dropped_newer.len() == run.depth &&
			self.dropped_newer.last() == Some(&run.target) &&
			matches!(self.newer_page, PageQuery::Loading(_))
	}

	/// The product gave the page `run` asked for.
	///
	/// The newest page can gain messages while it is out of the window, so
	/// when the run asks the newest page, it goes on with older pages until
	/// one meets the window, and no message goes missing between them. A gap
	/// that does not close within [`WindowLimits::page_run_limit`] pages
	/// restarts the window from the newest pages.
	pub fn take_newer_page(
		&mut self,
		run: &mut NewerRun,
		page: ProductChatMessagesQueryResponse,
	) -> NewerStep {
		if !self.continues(run) {
			self.newer_page = PageQuery::Idle;
			return NewerStep::Stale;
		}
		run.asked += 1;
		let ids = page.messages.iter().map(|message| message.message_id.clone()).collect();
		let fetched = Page { anchor: run.request.clone(), next: page.next.clone(), ids };
		let meets = self.meets_window(&fetched);
		run.pages.insert(0, (fetched, run.asked_at));
		run.messages.extend(page.messages);
		if !run.closes_gap || meets {
			return NewerStep::Added(self.append_newer(run));
		}
		if run.asked >= self.limits.page_run_limit {
			self.pages.clear();
			self.dropped_older.clear();
			self.dropped_newer.truncate(1);
			return NewerStep::Added(self.append_newer(run));
		}
		run.request = ChatPageAnchor::Before { cursor: page.next };
		run.asked_at = self.newer_page.recorded();
		NewerStep::AskAgain
	}

	/// Whether `page`, asked before a newer page, touches the newest page of
	/// the window.
	fn meets_window(&self, page: &Page) -> bool {
		let Some(newest) = self.pages.last() else {
			return true;
		};
		page.next.is_none() ||
			page.ids.iter().any(|id| newest.ids.contains(id)) ||
			newest.anchor == (ChatPageAnchor::Before { cursor: page.next.clone() })
	}

	fn append_newer(&mut self, run: &mut NewerRun) -> usize {
		self.dropped_newer.pop();
		// The window keeps its copy of a message it holds: the feed changed
		// it while the run loaded.
		for message in run.messages.drain(..) {
			if !self.contains(&message.message_id) {
				self.messages.insert(message.message_id.clone(), message);
			}
		}
		let mut fresh = Vec::new();
		for (mut page, asked_at) in run.pages.drain(..) {
			page.ids.retain(|id| !self.pages.iter().any(|kept| kept.ids.contains(id)));
			fresh.extend(page.ids.iter().map(|id| (id.clone(), asked_at)));
			self.pages.push(page);
		}
		let added = fresh.len();
		let changes = mem::take(&mut self.newer_page);
		let deleted = self.catch_up_edge(changes, fresh);
		self.drop_older_pages();
		self.forget_unplaced();
		added.saturating_sub(deleted)
	}

	/// Apply the change log of an edge page to the messages it added.
	/// Answers how many of them a change deleted.
	fn catch_up_edge(&mut self, query: PageQuery, mut fresh: Vec<(String, usize)>) -> usize {
		match query {
			PageQuery::Loading(changes) => self.catch_up(changes, &mut fresh),
			PageQuery::Idle | PageQuery::Overflow => 0,
		}
	}

	/// Apply `changes` that arrived while pages loaded to the messages they
	/// added, `fresh`, each with the length of the log when its page was
	/// asked: the page holds the changes before. The window applied every
	/// change live to the messages it held. A new message the window does not
	/// hold goes last, as it would have live. The caller enforces the window
	/// limit afterwards, so a deletion here never costs a message the window
	/// had room for. Answers how many of the messages a change deleted.
	fn catch_up(&mut self, changes: Vec<PageChange>, fresh: &mut Vec<(String, usize)>) -> usize {
		// The messages the pages added lead `fresh`. A deleted one leaves the
		// lead, so a message that reuses its id does not count again.
		let mut answered = fresh.len();
		let mut deleted = 0;
		for (index, change) in changes.into_iter().enumerate() {
			match change {
				PageChange::Feed(update) => {
					let id = updated_message(&update).to_owned();
					let applies = takes_change(fresh.as_slice(), &id, index);
					match *update {
						ChatFeedUpdate::New(message) => {
							if applies {
								self.place_last(message);
							} else if !fresh.iter().any(|(added, _)| *added == id) &&
								!self.contains(&id)
							{
								fresh.push((id, index));
								self.place_last(message);
							}
						},
						ChatFeedUpdate::Deleted { .. } if applies => {
							if let Some(position) =
								fresh[..answered].iter().position(|(added, _)| *added == id) &&
								self.contains(&id)
							{
								fresh.remove(position);
								answered -= 1;
								deleted += 1;
							}
							self.delete(&id);
						},
						update if applies => self.apply_feed(update),
						_ => {},
					}
				},
				PageChange::Accepted(change) => {
					if takes_change(fresh.as_slice(), &change.message_id, index) {
						self.modify(&change.message_id, |message| change.field.apply(message));
					}
				},
				PageChange::Seen(mark) => {
					self.clear_unseen(&mark, |id| takes_change(fresh.as_slice(), id, index));
					self.reported_seen = Some(mark);
				},
			}
		}
		deleted
	}

	/// Whether the window holds `message_id`.
	pub fn contains(&self, message_id: &str) -> bool {
		self.pages.iter().any(|page| page.ids.iter().any(|id| id == message_id))
	}

	/// The messages of the window, oldest first.
	pub fn messages(&self) -> Vec<WindowMessage> {
		let ids = self.ordered_ids();
		let seen_index = self
			.seen
			.as_ref()
			.and_then(|seen| ids.iter().position(|id| **id == seen.message_id));
		ids.iter()
			.enumerate()
			.filter_map(|(index, id)| {
				let message = self.visible(id)?;
				let seen_here = match (seen_index, &self.seen) {
					(Some(seen_index), _) => index <= seen_index,
					(None, Some(seen)) => message.timestamp <= seen.timestamp,
					(None, None) => false,
				};
				Some(WindowMessage { unread: is_unread(&message) && !seen_here, message })
			})
			.collect()
	}

	/// Change the window as the product's feed update says.
	pub fn apply(&mut self, update: ChatFeedUpdate) {
		match &update {
			ChatFeedUpdate::New(message) | ChatFeedUpdate::Replaced(message) => {
				self.pending.retain(|change| change.message_id != message.message_id);
			},
			ChatFeedUpdate::Deleted { message_id } => {
				self.pending.retain(|change| change.message_id != *message_id);
			},
			ChatFeedUpdate::Edited { message_id, body, .. } => {
				self.supersede(message_id, |field| match field {
					Field::Edit { body: pending, .. } => Some(pending == body),
					Field::Reaction { .. } => None,
				});
			},
			ChatFeedUpdate::ReactionPlaced { message_id, participant_id, emoji } |
			ChatFeedUpdate::ReactionRemoved { message_id, participant_id, emoji }
				if participant_id == USER =>
			{
				let placed = matches!(update, ChatFeedUpdate::ReactionPlaced { .. });
				self.supersede(message_id, |field| match field {
					Field::Reaction { emoji: pending, placed: wanted } => {
						Some(pending == emoji && *wanted == placed)
					},
					Field::Edit { .. } => None,
				});
			},
			_ => {},
		}
		self.record(|| PageChange::Feed(Box::new(update.clone())));
		self.apply_feed(update);
	}

	/// An echo confirms the matching operation, not later changes. A different
	/// authoritative value supersedes all pending writes to that field.
	fn supersede(&mut self, message_id: &str, matches_field: impl Fn(&Field) -> Option<bool>) {
		let mut confirmed = false;
		self.pending.retain(|change| {
			if confirmed || change.message_id != message_id {
				return true;
			}
			let Some(matches) = matches_field(&change.field) else { return true };
			confirmed = matches;
			false
		});
	}

	fn apply_feed(&mut self, update: ChatFeedUpdate) {
		match update {
			ChatFeedUpdate::New(message) => self.insert(message),
			ChatFeedUpdate::Edited { message_id, body, edited_at } => {
				self.modify(&message_id, |message| {
					message.body = body;
					message.edited_at = Some(edited_at);
				})
			},
			ChatFeedUpdate::Replaced(message) => {
				let message_id = message.message_id.clone();
				self.modify(&message_id, |held| *held = message);
			},
			ChatFeedUpdate::ReactionPlaced { message_id, participant_id, emoji } => self
				.modify(&message_id, |message| {
					adjust_reaction(message, &emoji, &participant_id, true)
				}),
			ChatFeedUpdate::ReactionRemoved { message_id, participant_id, emoji } => self
				.modify(&message_id, |message| {
					adjust_reaction(message, &emoji, &participant_id, false)
				}),
			ChatFeedUpdate::StatusChanged { message_id, status } => {
				self.modify(&message_id, |message| message.status = status)
			},
			ChatFeedUpdate::Deleted { message_id } => self.delete(&message_id),
		}
	}

	/// Show a message the product gave as new, last: the product orders its
	/// messages. A message the window holds already takes the new content in
	/// its place. While the newest pages are out of the window, the message
	/// comes back with them.
	pub fn insert_live(&mut self, message: ChatMessage) {
		self.apply(ChatFeedUpdate::New(message));
	}

	fn insert(&mut self, message: ChatMessage) {
		if self.place_last(message) {
			self.drop_older_pages();
			self.forget_unplaced();
		}
	}

	/// Put `message` last, or its content in place when the window holds it.
	/// Answers whether the window gained a message, which can pass the
	/// window limit.
	fn place_last(&mut self, message: ChatMessage) -> bool {
		if self.contains(&message.message_id) {
			self.messages.insert(message.message_id.clone(), message);
			return false;
		}
		if !self.is_at_newest_end() {
			return false;
		}
		if self.pages.is_empty() {
			self.pages.push(Page { anchor: newest_anchor(), next: None, ids: Vec::new() });
		}
		let newest = self.pages.last_mut().expect("the window has a page");
		newest.ids.push(message.message_id.clone());
		self.messages.insert(message.message_id.clone(), message);
		true
	}

	/// Show the user's edit of `message_id` before the product answers.
	/// `None` when the window does not hold the message.
	pub fn begin_edit(
		&mut self,
		message_id: &str,
		text: String,
		edited_at: u64,
	) -> Option<(ChatUserAction, WindowUndo)> {
		let body = edited_body(&self.visible(message_id)?.body, text);
		let undo = self.begin(message_id, Field::Edit { body: body.clone(), edited_at });
		let action = ChatUserAction::EditMessage { message_id: message_id.to_owned(), body };
		Some((action, undo))
	}

	/// Show the user's reaction `emoji` on `message_id` before the product
	/// answers: placed when the user has not reacted with it, removed when
	/// the user has. The user has one reaction on a message, so a new one
	/// replaces the one before. `None` when the window does not hold the
	/// message.
	pub fn begin_reaction(
		&mut self,
		message_id: &str,
		emoji: String,
	) -> Option<(ChatUserAction, WindowUndo)> {
		let placed = !self
			.visible(message_id)?
			.reactions
			.iter()
			.any(|reaction| reaction.emoji == emoji && reaction.reacted_by_user);
		let undo = self.begin(message_id, Field::Reaction { emoji: emoji.clone(), placed });
		let message_id = message_id.to_owned();
		let action = if placed {
			ChatUserAction::ReactionPlaced { message_id, emoji }
		} else {
			ChatUserAction::ReactionRemoved { message_id, emoji }
		};
		Some((action, undo))
	}

	fn visible(&self, id: &str) -> Option<ChatMessage> {
		let mut message = self.messages.get(id)?.clone();
		for change in &self.pending {
			if change.message_id == id {
				change.field.apply(&mut message);
			}
		}
		Some(message)
	}

	fn begin(&mut self, message_id: &str, field: Field) -> WindowUndo {
		let id = WindowUndo(self.next_change);
		self.next_change += 1;
		self.pending
			.push(PendingChange { id, message_id: message_id.to_owned(), field });
		id
	}

	/// Keep this change beneath any later optimistic writes to the same field.
	///
	/// A deletion or a superseding feed update already settled the change.
	pub fn accept(&mut self, undo: WindowUndo) {
		let Some(index) = self.pending.iter().position(|change| change.id == undo) else {
			return;
		};
		let accepted = self.pending.remove(index);
		self.pending.retain(|change| {
			change.id.0 > undo.0 ||
				change.message_id != accepted.message_id ||
				mem::discriminant(&change.field) != mem::discriminant(&accepted.field)
		});
		self.modify(&accepted.message_id, |message| accepted.field.apply(message));
		self.record(|| PageChange::Accepted(Box::new(accepted.clone())));
	}

	/// Drop just the refused operation, revealing the latest accepted value.
	///
	/// Other operations, receipts and the reactions of peers are independent.
	pub fn undo(&mut self, undo: WindowUndo) {
		self.pending.retain(|change| change.id != undo);
	}

	/// Remove `message_id` from the window and any pending page.
	///
	/// Even a message not yet visible can arrive in that page.
	pub fn remove(&mut self, message_id: &str) {
		self.apply(ChatFeedUpdate::Deleted { message_id: message_id.to_owned() });
	}

	fn delete(&mut self, message_id: &str) {
		if self.messages.remove(message_id).is_none() {
			return;
		}
		for page in &mut self.pages {
			page.ids.retain(|id| id != message_id);
		}
	}

	/// The user saw `message_ids` on the screen. Answers the message the
	/// host tells the product the user saw, if it has news for the product:
	/// the newest message of them, when it is newer than the last one the host
	/// told, or when the user saw a message or a reaction the product still
	/// gives as unseen.
	pub fn mark_seen(&mut self, message_ids: &[String]) -> Option<SeenMark> {
		let ids = self.ordered_ids();
		let newest_index = ids.iter().rposition(|id| message_ids.contains(id))?;
		let newest = self.messages.get(ids[newest_index])?;
		let newest =
			SeenMark { message_id: newest.message_id.clone(), timestamp: newest.timestamp };
		let moves_seen = is_newer(&newest, self.seen.as_ref(), &ids);
		let news = self.is_news(&newest);
		if moves_seen {
			self.seen = Some(newest.clone());
		}
		news.then_some(newest)
	}

	/// Whether telling the product the user saw up to `mark` is news: it
	/// passes the last mark the product took, or a reaction up to it is still
	/// unseen. A message the product still gives as `Delivered` is not news
	/// again once the product took a mark past it.
	pub fn is_news(&self, mark: &SeenMark) -> bool {
		let ids = self.ordered_ids();
		let up_to = ids
			.iter()
			.position(|id| **id == mark.message_id)
			.map_or(&ids[..0], |end| &ids[..=end]);
		is_newer(mark, self.reported_seen.as_ref(), &ids) ||
			up_to.iter().any(|id| {
				self.messages
					.get(*id)
					.is_some_and(|message| message.reactions.iter().any(|reaction| reaction.unseen))
			})
	}

	/// The product took the `Seen` of `mark`, so the reactions up to it are
	/// seen too.
	pub fn seen_reported(&mut self, mark: SeenMark) {
		self.record(|| PageChange::Seen(mark.clone()));
		self.clear_unseen(&mark, |_| true);
		self.reported_seen = Some(mark);
	}

	/// Mark seen the reactions on the messages `chosen` names up to `mark`.
	fn clear_unseen(&mut self, mark: &SeenMark, chosen: impl Fn(&str) -> bool) {
		let ids: Vec<String> = self.ordered_ids().into_iter().cloned().collect();
		if let Some(end) = ids.iter().position(|id| *id == mark.message_id) {
			for id in ids[..=end].iter().filter(|id| chosen(id.as_str())) {
				self.modify(id, |message| {
					for reaction in &mut message.reactions {
						reaction.unseen = false;
					}
				});
			}
		}
	}

	fn ordered_ids(&self) -> Vec<&String> {
		self.pages.iter().flat_map(|page| page.ids.iter()).collect()
	}

	fn modify(&mut self, message_id: &str, change: impl FnOnce(&mut ChatMessage)) {
		if let Some(message) = self.messages.get_mut(message_id) {
			change(message);
		}
	}

	/// Take the messages of a page that the window does not hold yet, and
	/// answer their ids.
	fn add(&mut self, messages: Vec<ChatMessage>) -> Vec<String> {
		let mut ids = Vec::new();
		for message in messages {
			if self.contains(&message.message_id) || ids.contains(&message.message_id) {
				continue;
			}
			ids.push(message.message_id.clone());
			self.messages.insert(message.message_id.clone(), message);
		}
		ids
	}

	fn count(&self) -> usize {
		self.pages.iter().map(|page| page.ids.len()).sum()
	}

	fn drop_newer_pages(&mut self) {
		while self.count() > self.limits.window_limit && self.pages.len() > 1 {
			let page = self.pages.pop().expect("the window has more than one page");
			self.dropped_newer.push(page.anchor);
		}
		self.forget_unplaced();
	}

	fn drop_older_pages(&mut self) {
		while self.count() > self.limits.window_limit && self.pages.len() > 1 {
			let page = self.pages.remove(0);
			self.dropped_older.push(page.anchor);
		}
		self.trim_newest_page();
	}

	/// A single page that grew past the limit with live messages loses its
	/// oldest messages. It keeps its cursor, so a later older page skips them.
	fn trim_newest_page(&mut self) {
		let excess = self.count().saturating_sub(self.limits.window_limit);
		if let Some(newest) = self.pages.last_mut() {
			let excess = excess.min(newest.ids.len());
			newest.ids = newest.ids.split_off(excess);
		}
		self.forget_unplaced();
	}

	/// Drop the messages no page places any more.
	fn forget_unplaced(&mut self) {
		let pages = &self.pages;
		self.messages.retain(|id, _| pages.iter().any(|page| page.ids.contains(id)));
	}
}

/// Whether `mark` is newer than `than`: later in the window when it holds
/// both, else later in time.
fn is_newer(mark: &SeenMark, than: Option<&SeenMark>, ids: &[&String]) -> bool {
	let Some(than) = than else {
		return true;
	};
	if than.message_id == mark.message_id {
		return false;
	}
	let position = |id: &str| ids.iter().position(|held| *held == id);
	match (position(&mark.message_id), position(&than.message_id)) {
		(Some(index), Some(than_index)) => index > than_index,
		_ => mark.timestamp > than.timestamp,
	}
}

/// The request for the newest page of a room.
fn newest_anchor() -> ChatPageAnchor {
	ChatPageAnchor::Before { cursor: None }
}

/// Messages a page added, each taking every change since the log started.
fn asked_first(ids: Vec<String>) -> Vec<(String, usize)> {
	ids.into_iter().map(|id| (id, 0)).collect()
}

/// Whether the change at `index` of a change log applies to `message_id`:
/// a page added the message, and the change is not older than its request.
fn takes_change(fresh: &[(String, usize)], message_id: &str, index: usize) -> bool {
	fresh.iter().any(|(id, asked_at)| id == message_id && index >= *asked_at)
}

/// The message a feed update changes.
fn updated_message(update: &ChatFeedUpdate) -> &str {
	match update {
		ChatFeedUpdate::New(message) | ChatFeedUpdate::Replaced(message) => &message.message_id,
		ChatFeedUpdate::Edited { message_id, .. } |
		ChatFeedUpdate::ReactionPlaced { message_id, .. } |
		ChatFeedUpdate::ReactionRemoved { message_id, .. } |
		ChatFeedUpdate::StatusChanged { message_id, .. } |
		ChatFeedUpdate::Deleted { message_id } => message_id,
	}
}

/// A message of another participant the product gives as not read by the
/// user yet.
fn is_unread(message: &ChatMessage) -> bool {
	message.origin.participant_id != USER && message.status == ChatMessageStatus::Delivered
}

/// The body of an edit: a caption keeps the media of its message.
fn edited_body(body: &ChatMessageBody, text: String) -> ChatMessageBody {
	match body {
		ChatMessageBody::RichText { media, .. } if !media.is_empty() => {
			ChatMessageBody::RichText { text: Some(text), media: media.clone() }
		},
		_ => ChatMessageBody::Text { text },
	}
}

/// Count a reaction once for each participant. The user's reaction sets
/// `reacted_by_user`; a reaction of another participant is unseen.
fn adjust_reaction(message: &mut ChatMessage, emoji: &str, participant_id: &str, placed: bool) {
	let by_user = participant_id == USER;
	let Some(index) = message.reactions.iter().position(|reaction| reaction.emoji == emoji) else {
		if placed {
			message.reactions.push(ChatReactionSummary {
				emoji: emoji.to_owned(),
				count: 1,
				reacted_by_user: by_user,
				unseen: !by_user,
			});
		}
		return;
	};
	let summary = &mut message.reactions[index];
	// The product can repeat the user's reaction that the window shows
	// already.
	if by_user && summary.reacted_by_user == placed {
		return;
	}
	if placed {
		summary.count += 1;
	} else {
		summary.count = summary.count.saturating_sub(1);
	}
	if by_user {
		summary.reacted_by_user = placed;
	} else if placed {
		summary.unseen = true;
	}
	if summary.count == 0 {
		message.reactions.remove(index);
	}
}

#[cfg(test)]
mod tests;
