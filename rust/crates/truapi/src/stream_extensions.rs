//! Stream combinators that `futures` lacks, called like its own.

use futures::{
	future::{self, Either},
	stream::{self, BoxStream, Stream, StreamExt},
};

/// Combinators for every stream that can be boxed.
pub trait StreamExtensions: Stream + Sized + Send + 'static {
	/// The items up to and including the first one `is_last` picks, then
	/// nothing.
	fn take_until_inclusive(
		self,
		is_last: impl Fn(&Self::Item) -> bool + Send + 'static,
	) -> BoxStream<'static, Self::Item>
	where
		Self::Item: Send,
	{
		stream::unfold(Some((self.boxed(), is_last)), |state| async move {
			let (mut items, is_last) = state?;
			let item = items.next().await?;
			let rest = (!is_last(&item)).then_some((items, is_last));
			Some((item, rest))
		})
		.boxed()
	}

	/// The items of the latest stream `self` yields.
	///
	/// Each stream `self` yields replaces the one before, which is dropped
	/// with whatever it had not yet yielded. Ends when the stream it follows
	/// ends, or when `self` ends before yielding one.
	fn switch_latest<T>(self) -> BoxStream<'static, T>
	where
		Self::Item: Stream<Item = T> + Send,
		T: Send + 'static,
	{
		enum Next<Followed, Item> {
			Stream(Option<Followed>),
			Item(Option<Item>),
		}

		let streams: Option<BoxStream<'static, Self::Item>> = Some(self.boxed());
		let followed: Option<BoxStream<'static, T>> = None;
		stream::unfold((streams, followed), |(mut streams, mut followed)| async move {
			loop {
				let next = match (streams.as_mut(), followed.as_mut()) {
					(Some(streams), Some(items)) => {
						match future::select(streams.next(), items.next()).await {
							Either::Left((stream, _)) => Next::Stream(stream),
							Either::Right((item, _)) => Next::Item(item),
						}
					},
					(Some(streams), None) => Next::Stream(streams.next().await),
					(None, Some(items)) => Next::Item(items.next().await),
					(None, None) => return None,
				};
				match next {
					Next::Stream(Some(stream)) => followed = Some(stream.boxed()),
					Next::Stream(None) => streams = None,
					Next::Item(Some(item)) => return Some((item, (streams, followed))),
					Next::Item(None) => return None,
				}
			}
		})
		.boxed()
	}

	/// The latest item of `self` paired with the latest item of `other`, each
	/// time either yields one.
	///
	/// The first pair comes once both have yielded. Ends when both have ended.
	#[cfg(not(target_arch = "wasm32"))]
	fn combine_latest<Other>(self, other: Other) -> BoxStream<'static, (Self::Item, Other::Item)>
	where
		Self::Item: Clone + Send,
		Other: Stream + Send + 'static,
		Other::Item: Clone + Send,
	{
		let changes = stream::select(self.map(Either::Left), other.map(Either::Right));
		let pairs = changes.scan((None, None), |(own_latest, other_latest), change| {
			match change {
				Either::Left(item) => *own_latest = Some(item),
				Either::Right(item) => *other_latest = Some(item),
			}
			future::ready(Some(own_latest.clone().zip(other_latest.clone())))
		});
		pairs.filter_map(future::ready).boxed()
	}

	/// The items without each `Ok` value equal to the last `Ok` value passed
	/// on. Every `Err` passes on, and does not count as a value.
	fn distinct_until_changed<T, E>(self) -> BoxStream<'static, Result<T, E>>
	where
		Self: Stream<Item = Result<T, E>>,
		T: PartialEq + Clone + Send + 'static,
		E: Send + 'static,
	{
		use core::future::ready;

		let mut last = None;
		let is_new = move |item: &Result<T, E>| {
			let Ok(value) = item else { return ready(true) };
			let previous = last.replace(value.clone());
			ready(previous.as_ref() != Some(value))
		};
		self.filter(is_new).boxed()
	}
}

impl<S: Stream + Send + 'static> StreamExtensions for S {}

#[cfg(test)]
mod tests;
