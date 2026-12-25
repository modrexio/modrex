use super::{LaunchError, matches_process};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use uuid::Uuid;
use zbus::{Fd, fdo};

const HOST_TIMEOUT: Duration = Duration::from_secs(5);
const OWNERSHIP_TIMEOUT: Duration = Duration::from_secs(2);
const PROBE_ARG: &str = "--modrex-ownership-probe";
const COMM_WIDTH: usize = 16;

/// Whether Modrex runs inside a Flatpak sandbox. Flatpak mounts /.flatpak-info into every
/// sandbox, and nothing outside one creates it.
pub(crate) fn inside() -> bool {
    static FLATPAK: OnceLock<bool> = OnceLock::new();
    *FLATPAK.get_or_init(|| {
        !matches!(
            fs::symlink_metadata("/.flatpak-info"),
            Err(error) if error.kind() == ErrorKind::NotFound
        )
    })
}

fn dbus_bytes(value: &OsStr) -> Result<Vec<u8>, LaunchError> {
    let bytes = value.as_bytes();
    if bytes.contains(&0) {
        return Err("Flatpak host command paths and arguments cannot contain a NUL byte".into());
    }
    let mut terminated = bytes.to_vec();
    terminated.push(0);
    Ok(terminated)
}

pub(super) fn host_command<'a>(
    cwd: &Path,
    argv: impl IntoIterator<Item = &'a OsStr>,
) -> Result<(), LaunchError> {
    let cwd = dbus_bytes(cwd.as_os_str())?;
    let argv = argv
        .into_iter()
        .map(dbus_bytes)
        .collect::<Result<Vec<_>, _>>()?;
    let null = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/null")
        .map_err(|error| {
            format!("Could not open /dev/null for the Flatpak host command: {error}")
        })?;
    let fds = HashMap::from([
        (0u32, Fd::from(&null)),
        (1, Fd::from(&null)),
        (2, Fd::from(&null)),
    ]);
    let env = HashMap::<&str, &str>::new();
    tauri::async_runtime::block_on(async {
        let connection = tokio::time::timeout(HOST_TIMEOUT, zbus::Connection::session())
            .await
            .map_err(|_| "Timed out connecting to D-Bus for the Flatpak host command")?
            .map_err(|error| {
                format!("Could not connect to D-Bus for the Flatpak host command: {error}")
            })?;
        // Zero flags inherit the host environment and let the game outlive this connection.
        let reply = tokio::time::timeout(
            HOST_TIMEOUT,
            connection.call_method(
                Some("org.freedesktop.Flatpak"),
                "/org/freedesktop/Flatpak/Development",
                Some("org.freedesktop.Flatpak.Development"),
                "HostCommand",
                &(cwd, argv, fds, env, 0u32),
            ),
        )
        .await
        .map_err(|_| {
            LaunchError::StatusUnknown(
                "Flatpak did not return a host PID before the timeout".into(),
            )
        })?
        .map_err(host_command_error)?;
        let pid = reply.body().deserialize::<u32>().map_err(|error| {
            LaunchError::StatusUnknown(format!("Could not read the Flatpak host PID: {error}"))
        })?;
        if pid == 0 {
            return Err(LaunchError::StatusUnknown(
                "Flatpak returned a zero host PID".into(),
            ));
        }
        Ok(())
    })
}

fn host_command_error(error: zbus::Error) -> LaunchError {
    match &error {
        zbus::Error::FDO(reply)
            if matches!(
                reply.as_ref(),
                fdo::Error::NoReply(_)
                    | fdo::Error::Timeout(_)
                    | fdo::Error::TimedOut(_)
                    | fdo::Error::Disconnected(_)
            ) =>
        {
            LaunchError::StatusUnknown(error.to_string())
        }
        zbus::Error::FDO(_) | zbus::Error::MethodError(..) => {
            format!("Flatpak rejected the host launch: {error}").into()
        }
        zbus::Error::Unsupported => {
            format!("Could not send the Flatpak host command: {error}").into()
        }
        _ => LaunchError::StatusUnknown(error.to_string()),
    }
}

struct HostProcess<'a> {
    pid: i32,
    comm: &'a str,
    args: String,
}

fn parse_ps(output: &str) -> Result<Vec<HostProcess<'_>>, String> {
    if output.is_empty() {
        return Err("The Flatpak host ps returned no process rows".into());
    }
    output
        .lines()
        .enumerate()
        .map(|(index, line)| {
            parse_ps_row(line)
                .ok_or_else(|| format!("Malformed Flatpak host ps output on line {}", index + 1))
        })
        .collect()
}

fn parse_ps_row(line: &str) -> Option<HostProcess<'_>> {
    let (pid, fields) = line.trim_start_matches(' ').split_once(' ')?;
    if !pid.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let pid = pid.parse::<i32>().ok().filter(|pid| *pid > 0)?;
    let (comm, args) = fields.split_at_checked(COMM_WIDTH)?;
    let comm = comm.trim();
    // A process can rename itself to blanks, and procps then prints an empty name column.
    let args = args.strip_prefix(' ')?;
    Some(HostProcess {
        pid,
        comm,
        args: args.to_string(),
    })
}

fn run_host_tool(tool: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut command = tokio::process::Command::new("flatpak-spawn");
    // flatpak-spawn otherwise starts the tool in Modrex's own working directory, which can
    // exist only inside the sandbox, and the host then refuses to run it.
    command
        .args(["--host", "--directory=/", "--env=LC_ALL=C", tool])
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let output = tauri::async_runtime::block_on(async {
        tokio::time::timeout(HOST_TIMEOUT, command.output()).await
    })
    .map_err(|_| format!("Timed out running {tool} on the Flatpak host"))?
    .map_err(|error| format!("Could not run {tool} on the Flatpak host: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Flatpak host {tool} failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

pub(super) fn matching_pids(process_names: &[&str]) -> Result<Vec<i32>, String> {
    let stdout = run_host_tool("ps", &["-eo", "pid=,comm:16=,args=", "ww"])?;
    let output = String::from_utf8(stdout)
        .map_err(|error| format!("Invalid text from the Flatpak host ps: {error}"))?;
    Ok(parse_ps(&output)?
        .into_iter()
        .filter(|process| {
            process_names.iter().any(|name| {
                matches_process(process.comm, std::slice::from_ref(&process.args), name)
            })
        })
        .map(|process| process.pid)
        .collect())
}

pub(super) fn kill_games(process_names: &[&str]) -> Result<(), String> {
    let pids = matching_pids(process_names)?;
    if pids.is_empty() {
        return Ok(());
    }
    let pids: Vec<String> = pids.into_iter().map(|pid| pid.to_string()).collect();
    let mut args = vec!["-KILL"];
    args.extend(pids.iter().map(String::as_str));
    run_host_tool("kill", &args)?;
    Ok(())
}

static OWNERSHIP_PROBE: OnceLock<(Uuid, AtomicBool)> = OnceLock::new();

fn probe_nonce(argv: &[String]) -> Option<Uuid> {
    let [flag, nonce] = argv else {
        return None;
    };
    if flag != PROBE_ARG {
        return None;
    }
    Uuid::parse_str(nonce).ok()
}

pub(crate) fn handle_ownership_probe(argv: &[String]) -> bool {
    let Some(nonce) = probe_nonce(argv) else {
        return false;
    };
    if let Some((_, seen)) = OWNERSHIP_PROBE
        .get()
        .filter(|(expected, _)| nonce == *expected)
    {
        seen.store(true, Ordering::Release);
    }
    true
}

pub(crate) fn verify_single_instance(identifier: &str) -> Result<(), String> {
    if !inside() {
        return Ok(());
    }
    verify_ownership(identifier).map_err(|error| {
        format!(
            "Another Modrex may be running, or this Flatpak may lack the modrex.SingleInstance own-name permission.\n\n{error}"
        )
    })
}

fn verify_ownership(identifier: &str) -> Result<(), String> {
    let (nonce, seen) = OWNERSHIP_PROBE.get_or_init(|| (Uuid::new_v4(), AtomicBool::new(false)));
    let name = format!("{identifier}.SingleInstance");
    let path = format!("/{}", name.replace('.', "/").replace('-', "_"));
    let cwd = std::env::current_dir()
        .map_err(|error| format!("Could not read the current directory: {error}"))?;
    let argv = [PROBE_ARG.to_string(), nonce.to_string()];

    tauri::async_runtime::block_on(async {
        tokio::time::timeout(OWNERSHIP_TIMEOUT, async {
            let connection = zbus::Connection::session().await?;
            connection
                .call_method(
                    Some(name.as_str()),
                    path.as_str(),
                    Some("org.SingleInstance.DBus"),
                    "ExecuteCallback",
                    &(argv.as_slice(), cwd.to_string_lossy().as_ref()),
                )
                .await?;
            Ok::<_, zbus::Error>(())
        })
        .await
    })
    .map_err(|_| "Timed out checking Modrex's single-instance D-Bus ownership")?
    .map_err(|error| {
        format!("Could not check Modrex's single-instance D-Bus ownership: {error}")
    })?;
    // ExecuteCallback replies after invoking the callback, so the nonce must already be seen.
    if !seen.load(Ordering::Acquire) {
        return Err("This Modrex process did not receive its single-instance probe".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    #[test]
    fn ps_rows_keep_spaces_in_comm_and_the_full_command_line() {
        let args = format!(
            "/usr/bin/wine {} /games/PAYDAY2/payday2_win32_release.exe",
            "arg ".repeat(80)
        );
        let output = format!(
            "      7 {:16} {args}\n    415 {:16} [worker]\n",
            "proton wrapper", "worker"
        );
        let rows = parse_ps(&output).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].pid, 7);
        assert_eq!(rows[0].comm, "proton wrapper");
        assert_eq!(rows[0].args, args);
        assert!(matches_process(
            rows[0].comm,
            std::slice::from_ref(&rows[0].args),
            "payday2_win32_release"
        ));
        assert_eq!(rows[1].pid, 415);
        assert_eq!(rows[1].comm, "worker");
        assert_eq!(rows[1].args, "[worker]");
    }

    #[test]
    fn a_blank_process_name_still_parses_and_the_game_beside_it_matches() {
        let output = format!(
            "     12 {:16} renamed\n     40 {:16} /games/PAYDAY3/PAYDAY3Client-Win64-Shipping.exe\n",
            "", "PAYDAY3Client-Wi"
        );
        let rows = parse_ps(&output).unwrap();
        assert_eq!(rows[0].pid, 12);
        assert_eq!(rows[0].comm, "");
        assert!(matches_process(
            rows[1].comm,
            std::slice::from_ref(&rows[1].args),
            "PAYDAY3Client-Win64-Shipping"
        ));
    }

    #[test]
    fn ps_rejects_bad_rows_and_pids_outside_the_positive_pid_range() {
        assert!(parse_ps("").is_err());
        for row in [
            "x                ps ps",
            "1 short ps",
            "1                 ps",
        ] {
            assert!(parse_ps(row).is_err(), "{row}");
        }
        for pid in ["0", "-1", "+1", "2147483648"] {
            assert!(parse_ps(&format!("{pid} {:16} ps", "ps")).is_err());
        }
        assert!(parse_ps("1 ps               ps\n\n").is_err());
    }

    #[test]
    fn host_command_bytes_preserve_non_utf8_and_reject_embedded_nuls() {
        assert_eq!(
            dbus_bytes(OsStr::from_bytes(b"/game/\xff")).unwrap(),
            b"/game/\xff\0"
        );
        assert!(dbus_bytes(OsStr::from_bytes(b"bad\0arg")).is_err());
    }

    #[test]
    fn host_command_errors_distinguish_rejection_from_a_lost_reply() {
        let call =
            zbus::Message::method_call("/org/freedesktop/Flatpak/Development", "HostCommand")
                .build(&())
                .unwrap();
        let error_reply = |name| {
            zbus::Message::error(&call.header(), name)
                .build(&"test error")
                .unwrap()
                .into()
        };
        assert_matches!(
            host_command_error(error_reply("org.freedesktop.DBus.Error.AccessDenied")),
            LaunchError::Failed(_)
        );
        assert_matches!(
            host_command_error(error_reply("org.freedesktop.Flatpak.Error.Failed")),
            LaunchError::Failed(_)
        );
        for name in [
            "org.freedesktop.DBus.Error.NoReply",
            "org.freedesktop.DBus.Error.Timeout",
            "org.freedesktop.DBus.Error.TimedOut",
            "org.freedesktop.DBus.Error.Disconnected",
        ] {
            assert_matches!(
                host_command_error(error_reply(name)),
                LaunchError::StatusUnknown(_)
            );
        }
        let disconnect = std::io::Error::from(ErrorKind::BrokenPipe);
        assert_matches!(
            host_command_error(zbus::Error::InputOutput(disconnect.into())),
            LaunchError::StatusUnknown(_)
        );
    }

    #[test]
    fn ownership_probe_requires_a_flag_and_uuid_only() {
        let id = Uuid::new_v4();
        let argv = [PROBE_ARG.into(), id.to_string()];
        assert_eq!(probe_nonce(&argv), Some(id));
        assert!(probe_nonce(&argv[..1]).is_none());
        assert!(probe_nonce(&[PROBE_ARG.into(), "modrex://link".into()]).is_none());
        assert!(probe_nonce(&["modrex".into(), argv[0].clone(), argv[1].clone()]).is_none());
    }
}
