/// An `io::ErrorKind` in the name a marker carries it under.
///
/// The kind is a closed set, so naming each one here keeps it a label: the
/// value is written in this source rather than taken from the error, and the
/// error's own `Display`, which is the operating system's sentence and can
/// carry a path or an address, never travels.
///
/// Every kind the standard library has stabilized is named, so the arm below
/// them is reached only by one stabilized after this was written. `ErrorKind`
/// is `#[non_exhaustive]`, so such a kind cannot be a compile error the way a
/// closed enum's new variant is. It arrives as `unnamed`, kept apart from the
/// `Other` the standard library itself defines, so the two are
/// distinguishable in a query and adding a name here is a visible decision
/// rather than a silent one.
pub fn io_kind_tag(kind: std::io::ErrorKind) -> &'static str {
	use std::io::ErrorKind;

	match kind {
		ErrorKind::NotFound => "not_found",
		ErrorKind::PermissionDenied => "permission_denied",
		ErrorKind::ConnectionRefused => "connection_refused",
		ErrorKind::ConnectionReset => "connection_reset",
		ErrorKind::HostUnreachable => "host_unreachable",
		ErrorKind::NetworkUnreachable => "network_unreachable",
		ErrorKind::ConnectionAborted => "connection_aborted",
		ErrorKind::NotConnected => "not_connected",
		ErrorKind::AddrInUse => "addr_in_use",
		ErrorKind::AddrNotAvailable => "addr_not_available",
		ErrorKind::NetworkDown => "network_down",
		ErrorKind::BrokenPipe => "broken_pipe",
		ErrorKind::AlreadyExists => "already_exists",
		ErrorKind::WouldBlock => "would_block",
		ErrorKind::NotADirectory => "not_a_directory",
		ErrorKind::IsADirectory => "is_a_directory",
		ErrorKind::DirectoryNotEmpty => "directory_not_empty",
		ErrorKind::ReadOnlyFilesystem => "read_only_filesystem",
		ErrorKind::StaleNetworkFileHandle => "stale_network_file_handle",
		ErrorKind::InvalidInput => "invalid_input",
		ErrorKind::InvalidData => "invalid_data",
		ErrorKind::TimedOut => "timed_out",
		ErrorKind::WriteZero => "write_zero",
		ErrorKind::StorageFull => "storage_full",
		ErrorKind::NotSeekable => "not_seekable",
		ErrorKind::QuotaExceeded => "quota_exceeded",
		ErrorKind::FileTooLarge => "file_too_large",
		ErrorKind::ResourceBusy => "resource_busy",
		ErrorKind::ExecutableFileBusy => "executable_file_busy",
		ErrorKind::Deadlock => "deadlock",
		ErrorKind::CrossesDevices => "crosses_devices",
		ErrorKind::TooManyLinks => "too_many_links",
		ErrorKind::InvalidFilename => "invalid_filename",
		ErrorKind::ArgumentListTooLong => "argument_list_too_long",
		ErrorKind::Interrupted => "interrupted",
		ErrorKind::Unsupported => "unsupported",
		ErrorKind::UnexpectedEof => "unexpected_eof",
		ErrorKind::OutOfMemory => "out_of_memory",
		ErrorKind::Other => "other",
		_ => "unnamed",
	}
}
