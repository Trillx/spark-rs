//! Reads an email's file in a process of its own. The files are strangers',
//! and a hostile one can crash its parser, keep it busy for ever or have it
//! fill the memory; this way that ends the reading, not the app. The process
//! is this same program, started with [`FLAG`].

use std::process::Stdio;
use std::time::Duration;

use spark_documents::{Reading, Request};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const FLAG: &str = "--read-document";
/// A file that takes longer isn't read.
const LIMIT: Duration = Duration::from_secs(60);
/// Said of one whose reading crashed.
const UNREADABLE: &str = "The file is damaged, or written in a way spark-rs can't read.";
/// Memory the reading may take.
const MEMORY: usize = 2 * 1024 * 1024 * 1024;

/// Whether this start of the program is to read a file: with the flag alone,
/// as an email link's launch carries arguments whoever made the link wrote.
pub fn requested(args: &[String]) -> bool {
    matches!(args, [_, flag] if flag == FLAG)
}

/// The reading process: takes a file on stdin, answers on stdout.
pub fn serve() -> std::io::Result<()> {
    // Unlimited, reading still works.
    let _ = limit_memory();
    spark_documents::serve(std::io::stdin().lock(), std::io::stdout().lock())
}

/// Reads `bytes` in a process of its own.
pub async fn read(request: &Request, bytes: &[u8]) -> Result<Reading, String> {
    if bytes.len() > spark_documents::MAX_FILE {
        return Err(spark_documents::too_big());
    }
    let program =
        std::env::current_exe().map_err(|e| format!("The file couldn't be read here: {e}."))?;
    let mut command = Command::new(program);
    command.arg(FLAG);
    read_in(command, LIMIT, request, bytes).await
}

async fn read_in(
    mut command: Command,
    limit: Duration,
    request: &Request,
    bytes: &[u8],
) -> Result<Reading, String> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // Also when the user stops the answer.
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
    let mut child = command
        .spawn()
        .map_err(|e| format!("The file couldn't be read here: {e}."))?;
    let stdin = child.stdin.take();
    let input = spark_documents::ask(request, bytes);
    let write = async move {
        if let Some(mut stdin) = stdin {
            // It may answer, or crash, before it has all of the file.
            let _ = stdin.write_all(&input).await;
        }
    };
    let done = tokio::time::timeout(limit, async {
        tokio::join!(write, child.wait_with_output()).1
    })
    .await
    .map_err(|_| "The file takes too long to read.".to_owned())?;
    done.ok()
        .and_then(|output| spark_documents::answer(&output.stdout))
        .unwrap_or_else(|| Err(UNREADABLE.into()))
}

#[cfg(target_os = "linux")]
fn limit_memory() -> std::io::Result<()> {
    let limit = libc::rlimit {
        rlim_cur: MEMORY as libc::rlim_t,
        rlim_max: MEMORY as libc::rlim_t,
    };
    // SAFETY: `limit` is a valid rlimit, only read during the call.
    match unsafe { libc::setrlimit(libc::RLIMIT_AS, &limit) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

#[cfg(windows)]
fn limit_memory() -> std::io::Result<()> {
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;

    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    limits.ProcessMemoryLimit = MEMORY;
    // SAFETY: `limits` outlives the call that reads it, and its size is
    // passed. The job's handle stays open until the process ends.
    unsafe {
        let job = CreateJobObjectW(None, None)?;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(job, GetCurrentProcess())?;
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn limit_memory() -> std::io::Result<()> {
    let _ = MEMORY;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Set for the test program started as the reading process.
    const CHILD: &str = "SPARK_TEST_READER";

    /// Not a test of its own: what `reading` starts.
    #[test]
    fn child() {
        match std::env::var(CHILD).as_deref() {
            Ok("reads") => {
                serve().unwrap();
                std::process::exit(0);
            }
            Ok("hangs") => std::thread::sleep(Duration::from_secs(60)),
            _ => {}
        }
    }

    fn reading(how: &str, limit: Duration, name: &str, bytes: &[u8]) -> Result<Reading, String> {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "ai::assistant::reader::tests::child"])
            .arg("--nocapture")
            .env(CHILD, how);
        let request = Request {
            name: name.into(),
            ..Request::default()
        };
        tauri::async_runtime::block_on(read_in(command, limit, &request, bytes))
    }

    #[test]
    fn only_its_flag_alone_starts_the_reader() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(requested(&args(&["spark", FLAG])));
        assert!(!requested(&args(&["spark"])));
        assert!(!requested(&args(&["spark", "mailto:a@b.example", FLAG])));
    }

    #[test]
    fn a_file_is_read_in_the_process() {
        let read = |name, bytes| reading("reads", LIMIT, name, bytes);
        assert_eq!(read("a.txt", b"Hello").unwrap().text, "Hello");
        assert!(read("a.bin", b"\0\x01").unwrap_err().contains(".bin"));
        // More than a pipe holds.
        let long = "line\n".repeat(400_000);
        assert!(read("a.txt", long.as_bytes()).unwrap().next.is_some());
    }

    /// A page that draws a form that draws itself: reading its text
    /// overflows the stack, which no `catch_unwind` stops.
    #[test]
    fn a_file_that_crashes_the_reader_is_only_unreadable() {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        let stream = "/F Do";
        let form = "/Resources << /XObject << /F 4 0 R >> >>";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] {form} /Contents 5 0 R >>"),
            format!(
                "<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] {form} /Length {} >>\nstream\n{stream}\nendstream",
                stream.len()
            ),
            format!(
                "<< /Length {} >>\nstream\n{stream}\nendstream",
                stream.len()
            ),
        ];
        for (n, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", n + 1).bytes());
        }
        let xref = pdf.len();
        pdf.extend(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        pdf.extend(format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF").bytes());
        let why = reading("reads", LIMIT, "a.pdf", &pdf).unwrap_err();
        assert_eq!(why, UNREADABLE);
    }

    #[test]
    fn a_file_that_takes_for_ever_is_given_up() {
        let start = Instant::now();
        let why = reading("hangs", Duration::from_millis(300), "a.txt", b"x").unwrap_err();
        assert!(why.contains("too long"), "{why}");
        assert!(start.elapsed() < Duration::from_secs(20));
    }
}
