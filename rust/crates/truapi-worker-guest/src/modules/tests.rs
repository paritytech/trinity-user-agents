use super::resolve_name;

/// A worker reads only its own folder, so a specifier that could name anything else must
/// not resolve at all.
#[test]
fn specifiers_resolve_inside_the_worker_folder_only() {
	let cases = [
		("worker.js", "./util.js", Some("util.js")),
		("lib/a.js", "./b.js", Some("lib/b.js")),
		("lib/a.js", "../c.js", Some("c.js")),
		("lib/a.js", "/c.js", Some("c.js")),
		("", "./worker.js", Some("worker.js")),
		("worker.js", "../secret.js", None),
		("lib/a.js", "../../secret.js", None),
		("lib/a.js", "/../secret.js", None),
		("worker.js", "react", None),
		("worker.js", "./", None),
	];
	let resolved: Vec<Option<String>> =
		cases.iter().map(|(base, specifier, _)| resolve_name(base, specifier)).collect();
	let expected: Vec<Option<String>> =
		cases.iter().map(|(_, _, name)| name.map(str::to_string)).collect();
	assert_eq!(resolved, expected);
}
