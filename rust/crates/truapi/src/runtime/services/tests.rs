use super::*;
use crate::{host_logic::statement_store::TopicFilterKind, test_support::signed_statement};

/// A statement that expires at `secs`, as the Statement Store encodes expiry:
/// the Unix time in its upper 32 bits.
fn expiring_at(secs: u64) -> latest::SignedStatement {
	latest::SignedStatement { expiry: Some(secs << 32), ..signed_statement([7; 32]) }
}

/// A statement kept while live is no longer shown once its expiry passes,
/// and is dropped from the cache.
#[test]
fn a_kept_statement_is_left_out_once_it_expires() {
	let product = ProductId::for_test("myapp.dot");
	let mut cache = StatementCache::default();
	cache.insert(product.clone(), expiring_at(1_000), 900);

	assert_eq!(
		cache.matching(&product, TopicFilterKind::MatchAny, &[[7; 32]], 1_000),
		vec![expiring_at(1_000)]
	);
	assert!(cache.matching(&product, TopicFilterKind::MatchAny, &[[7; 32]], 1_001).is_empty());
	assert!(cache.entries.is_empty());
}
