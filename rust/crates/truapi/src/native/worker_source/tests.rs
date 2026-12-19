use super::{WorkerFallback, WorkerSource};
use crate::ProductId;

fn resolve(published: Option<&str>, fallback: Option<WorkerFallback>) -> Option<WorkerSource> {
	super::resolve_worker_source(
		ProductId::for_test("shop.team.paseo"),
		published.map(str::to_owned),
		fallback,
	)
}

fn development(url: &str) -> WorkerFallback {
	WorkerFallback::Development { url: url.to_owned() }
}

fn installed() -> WorkerFallback {
	WorkerFallback::Installed { entrypoint: "ChatExtension/index.js".into() }
}

#[test]
fn a_published_worker_uses_the_applied_entry_even_with_a_local_script() {
	for fallback in [None, Some(installed()), Some(development("http://localhost:5173/test.js"))] {
		assert_eq!(
			resolve(Some("./src/worker.js"), fallback),
			Some(WorkerSource::Archive {
				content_id: ProductId::for_test("worker.shop.team.paseo"),
				entrypoint: "src/worker.js".into(),
			})
		);
	}
}

#[test]
fn an_unusable_published_entry_does_not_authorize_local_code() {
	for entry in [
		"",
		" ",
		"/worker.js",
		"../other.js",
		"src/../../other.js",
		"src\\file.js",
		"https://other.test/x.js",
		"//other.test/x.js",
		"%2e%2e/x.js",
		"javascript:alert(1)",
	] {
		assert_eq!(resolve(Some(entry), Some(installed())), None, "{entry:?}");
	}
}

#[test]
fn installed_files_belong_to_the_product_itself() {
	assert_eq!(resolve(None, None), None);
	assert_eq!(
		resolve(None, Some(installed())),
		Some(WorkerSource::Installed {
			content_id: ProductId::for_test("shop.team.paseo"),
			entrypoint: "ChatExtension/index.js".into(),
		})
	);
}

#[test]
fn development_modules_keep_their_origin_and_request_parameters() {
	assert_eq!(
		resolve(None, Some(development("http://127.0.0.1:5173/src/worker.js?rev=2#mod"))),
		Some(WorkerSource::Development {
			origin: "http://127.0.0.1:5173".into(),
			entrypoint: "/src/worker.js?rev=2#mod".into(),
		})
	);
}

#[test]
fn a_development_location_requires_a_web_origin_without_credentials() {
	for url in ["file:///tmp/module.js", "https://user:pass@example.org/worker.js", "entry.js"] {
		assert_eq!(resolve(None, Some(development(url))), None, "{url:?}");
	}
}
