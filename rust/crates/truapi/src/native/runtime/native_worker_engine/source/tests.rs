use super::{Error, MODULE_LIMIT, WorkerSource};
use std::fs;
use tokio::{
	io::{AsyncReadExt, AsyncWriteExt},
	net::TcpListener,
};

#[tokio::test]
async fn a_manifest_cannot_execute_another_products_script() {
	let directory = tempfile::tempdir().unwrap();
	let root = directory.path().join("product");
	fs::create_dir(&root).unwrap();
	let other = directory.path().join("other.js");
	fs::write(&other, "throw 1;").unwrap();
	let archive = |entrypoint: &str| WorkerSource::Archive {
		root: root.to_str().unwrap().to_string(),
		entrypoint: entrypoint.to_string(),
	};
	for entry in ["../other.js", other.to_str().unwrap(), "."] {
		std::assert_matches!(super::load(archive(entry)).await, Err(Error::Path));
	}
	#[cfg(unix)]
	{
		std::os::unix::fs::symlink(other, root.join("link.js")).unwrap();
		std::assert_matches!(super::load(archive("link.js")).await, Err(Error::Path));
	}
}

#[tokio::test]
async fn a_worker_cannot_run_a_truncated_or_lossily_decoded_module() {
	let directory = tempfile::tempdir().unwrap();
	let file = fs::File::create(directory.path().join("large.js")).unwrap();
	file.set_len(MODULE_LIMIT as u64 + 1).unwrap();
	let archive = WorkerSource::Archive {
		root: directory.path().to_str().unwrap().to_string(),
		entrypoint: "large.js".into(),
	};
	std::assert_matches!(super::load(archive).await, Err(Error::TooLarge));
	let installed = WorkerSource::Installed { source: vec![0xff] };
	std::assert_matches!(super::load(installed).await, Err(Error::Encoding(_)));
}

#[tokio::test]
async fn development_reads_the_requested_module_and_refuses_http_errors() {
	let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let url = format!("http://{}/worker.js?version=1", server.local_addr().unwrap());
	let serve = tokio::spawn(async move {
		for status in ["200 OK", "302 Found\r\nLocation: /other.js", "404 Not Found"] {
			let (mut stream, _) = server.accept().await.unwrap();
			let mut request = Vec::new();
			while !request.ends_with(b"\r\n\r\n") {
				request.push(stream.read_u8().await.unwrap());
			}
			assert!(
				request.starts_with(b"GET /worker.js?version=1 "),
				"only the configured URL may be requested, including its query"
			);
			let response = format!("HTTP/1.1 {status}\r\nContent-Length: 3\r\n\r\n1+1");
			stream.write_all(response.as_bytes()).await.unwrap();
		}
	});
	let source = || WorkerSource::Development { url: url.clone() };
	let module = super::load(source()).await.unwrap();
	assert_eq!((module.entry, module.source), (url.clone(), "1+1".into()));
	std::assert_matches!(
		super::load(source()).await,
		Err(Error::Status(reqwest::StatusCode::FOUND))
	);
	std::assert_matches!(
		super::load(source()).await,
		Err(Error::Status(reqwest::StatusCode::NOT_FOUND))
	);
	serve.await.unwrap();
	let local_file = WorkerSource::Development { url: "file:///worker.js".into() };
	std::assert_matches!(super::load(local_file).await, Err(Error::Url));
}
