//! The [.NET diagnostics protocol](https://github.com/dotnet/diagnostics/blob/main/documentation/design-docs/ipc-protocol.md), as far as loading a library needs it.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail, ensure};

/// How long the runtime may take, which is far more than it needs even in large programs.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(30);

/// How every message starts, in both directions.
const MAGIC: [u8; 14] = *b"DOTNET_IPC_V1\0";
/// The magic, the size of the message, the command and two reserved bytes.
const HEADER_LEN: usize = 20;
/// The command `AttachProfiler`, after the set of commands it belongs to.
const ATTACH_PROFILER: [u8; 2] = [0x03, 0x01];
/// The class to create, where hook libraries accept any because they have only one.
const CLASS_ID: [u8; 16] = [
    0xad, 0x32, 0x59, 0x0f, 0x06, 0xa3, 0x46, 0x9a, 0x84, 0x1b, 0xe6, 0xb4, 0xfe, 0xe3, 0x4c, 0xe4,
];

/// The runtime's `CORPROF_E_PROFILER_ALREADY_ACTIVE`.
const ALREADY_ACTIVE: i32 = 0x8013_136A_u32.cast_signed();

/// Returns the socket in `dir` on which the .NET runtime in process `pid` takes commands.
pub(crate) fn find_socket(dir: &Path, pid: u32) -> anyhow::Result<PathBuf> {
    let prefix = format!("dotnet-diagnostic-{pid}-");
    fs::read_dir(dir)
        .with_context(|| format!("can't list {}", dir.display()))?
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(&prefix) && name.ends_with("-socket")
        })
        // A crashed program leaves its socket behind, and a new one can get its pid.
        .max_by_key(|entry| entry.metadata().and_then(|meta| meta.modified()).ok())
        .map(|entry| entry.path())
        .with_context(|| {
            format!(
                "process {pid} has no .NET diagnostics socket in {}, so it is no .NET program, has diagnostics turned off or uses another TMPDIR",
                dir.display()
            )
        })
}

/// Makes the runtime at the other end of `stream` load `library` and give it `client_data`.
pub(crate) fn attach(
    stream: &mut (impl Read + Write),
    library: &Path,
    client_data: &[u8],
) -> anyhow::Result<()> {
    stream
        .write_all(&request(library, client_data)?)
        .context("can't send the command")?;
    let mut header = [0; HEADER_LEN];
    stream
        .read_exact(&mut header)
        .context("the runtime did not answer")?;
    ensure!(
        header.starts_with(&MAGIC),
        "the runtime sent an unknown answer"
    );
    let mut status = [0; 4];
    stream
        .read_exact(&mut status)
        .context("the runtime sent only half an answer")?;
    match i32::from_le_bytes(status) {
        0.. => Ok(()),
        ALREADY_ACTIVE => bail!(
            "hooks or another profiler are already loaded, and only a restart of the program makes room for new ones"
        ),
        error => bail!("the runtime refused the library with error {error:#010x}"),
    }
}

/// Returns the message that asks for `library`.
fn request(library: &Path, client_data: &[u8]) -> anyhow::Result<Vec<u8>> {
    let path = library
        .to_str()
        .with_context(|| format!("{} is not valid UTF-8", library.display()))?;
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let mut payload = Vec::new();
    payload.extend(u32::try_from(TIMEOUT.as_millis())?.to_le_bytes());
    payload.extend(CLASS_ID);
    payload.extend(u32::try_from(path.len())?.to_le_bytes());
    payload.extend(path.iter().flat_map(|unit| unit.to_le_bytes()));
    payload.extend(u32::try_from(client_data.len())?.to_le_bytes());
    payload.extend(client_data);

    let size =
        u16::try_from(HEADER_LEN + payload.len()).context("the path of the library is too long")?;
    let mut message = Vec::with_capacity(size.into());
    message.extend(MAGIC);
    message.extend(size.to_le_bytes());
    message.extend(ATTACH_PROFILER);
    message.extend([0; 2]);
    message.extend(payload);
    Ok(message)
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::os::unix::net::UnixStream;
    use std::thread;
    use std::time::SystemTime;

    use super::*;

    /// Sends the command to a runtime that answers `status`, and returns what each side got.
    fn exchange(library: &str, client_data: &[u8], status: i32) -> (anyhow::Result<()>, Vec<u8>) {
        let (mut client, mut runtime) = UnixStream::pair().unwrap();
        thread::scope(|scope| {
            let runtime = scope.spawn(move || {
                let mut header = [0; HEADER_LEN];
                runtime.read_exact(&mut header).unwrap();
                let size = u16::from_le_bytes([header[14], header[15]]);
                let mut payload = vec![0; usize::from(size) - HEADER_LEN];
                runtime.read_exact(&mut payload).unwrap();
                runtime
                    .write_all(b"DOTNET_IPC_V1\0\x18\0\xFF\0\0\0")
                    .unwrap();
                runtime.write_all(&status.to_le_bytes()).unwrap();
                [header.to_vec(), payload].concat()
            });
            let result = attach(&mut client, Path::new(library), client_data);
            (result, runtime.join().unwrap())
        })
    }

    /// Takes `len` bytes off the front, like the parser in the runtime.
    fn take<'a>(message: &mut &'a [u8], len: usize) -> &'a [u8] {
        message.split_off(..len).unwrap()
    }

    fn take_u32(message: &mut &[u8]) -> usize {
        let bytes = take(message, 4).try_into().unwrap();
        u32::from_le_bytes(bytes).try_into().unwrap()
    }

    #[test]
    fn sends_the_path_and_client_data_as_the_runtime_parses_them() {
        let (result, message) = exchange("/tmp/höoks.so", b"report", 0);
        result.unwrap();
        let mut message = message.as_slice();
        assert_eq!(take(&mut message, 14), b"DOTNET_IPC_V1\0");
        assert_eq!(take(&mut message, 6)[2..], [3, 1, 0, 0]);
        assert!(take_u32(&mut message) > 0, "the timeout");
        take(&mut message, 16);
        let units = take_u32(&mut message);
        let path: Vec<u16> = take(&mut message, units * 2)
            .as_chunks()
            .0
            .iter()
            .map(|&unit| u16::from_le_bytes(unit))
            .collect();
        assert_eq!(String::from_utf16(&path).unwrap(), "/tmp/höoks.so\0");
        let len = take_u32(&mut message);
        assert_eq!(take(&mut message, len), b"report");
        assert!(message.is_empty());
    }

    #[test]
    fn explains_that_a_profiler_is_already_loaded() {
        let (result, _) = exchange("/tmp/hooks.so", &[], ALREADY_ACTIVE);
        assert!(result.unwrap_err().to_string().contains("restart"));
    }

    #[test]
    fn shows_the_code_of_other_refusals() {
        let (result, _) = exchange("/tmp/hooks.so", &[], 0x8007_007E_u32.cast_signed());
        assert!(result.unwrap_err().to_string().contains("0x8007007e"));
    }

    #[test]
    fn refuses_a_path_that_does_not_fit_in_a_message() {
        let path = "a".repeat(usize::from(u16::MAX) / 2);
        assert!(request(Path::new(&path), &[]).is_err());
    }

    #[test]
    fn finds_the_newest_socket_of_the_process() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        for (name, age) in [
            ("dotnet-diagnostic-12-100-socket", 60),
            ("dotnet-diagnostic-12-200-socket", 10),
            ("dotnet-diagnostic-123-300-socket", 0),
            ("dotnet-diagnostic-12-400-other", 0),
        ] {
            let file = File::create(dir.path().join(name)).unwrap();
            file.set_modified(now - Duration::from_secs(age)).unwrap();
        }
        let socket = find_socket(dir.path(), 12).unwrap();
        assert!(socket.ends_with("dotnet-diagnostic-12-200-socket"));
        let error = find_socket(dir.path(), 1).unwrap_err().to_string();
        assert!(error.contains("process 1 has no .NET diagnostics socket"));
    }
}
