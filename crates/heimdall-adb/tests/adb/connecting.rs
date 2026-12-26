use std::net::TcpListener;
use std::time::Duration;

use heimdall_adb::{
    Command, Doubt, Limits, Obstacle, Output, RunError, check, grant_secure_settings, run,
};

use crate::phone::{Shell, Trust, client_key, listen, phone};

const PROGRAM: &str = "/data/app/heimdall/program.so";
const LIMITS: Limits = Limits {
    time: Duration::from_secs(10),
    stdout: 200_000,
};

async fn ask(port: u16) -> Result<Output, RunError> {
    let command = Command::program(PROGRAM, "7b7d").unwrap();
    run(port, &client_key(), &command, LIMITS).await
}

fn answer(stdout: &[&[u8]], stderr: &'static [u8], code: u8) -> Shell {
    Shell::Answer {
        stdout: stdout.iter().map(|part| part.to_vec()).collect(),
        stderr,
        code,
    }
}

#[tokio::test]
async fn the_answer_arrives_whole_and_apart_from_the_log() {
    let shell = answer(&[b"{\"ok\":", b"1}"], b"a note", 0);
    let (port, serving) = phone(Trust::Known, shell);
    let output = ask(port).await.unwrap();
    assert_eq!(output.stdout, b"{\"ok\":1}");
    assert_eq!(output.stderr, "a note");
    let asked = serving.join().unwrap().unwrap();
    assert_eq!(asked, format!("shell,v2,raw:exec '{PROGRAM}' 7b7d\0"));
}

#[tokio::test]
async fn a_check_ends_without_asking_for_anything() {
    let (port, serving) = phone(Trust::Known, Shell::Hang);
    assert_eq!(check(port, &client_key()).await, Ok(()));
    assert_eq!(serving.join().unwrap(), None);
}

#[tokio::test]
async fn a_key_the_phone_does_not_know_is_told_apart() {
    let (port, _serving) = phone(Trust::Unknown, Shell::Hang);
    let refused = ask(port).await;
    assert_eq!(refused, Err(RunError::NotStarted(Obstacle::KeyRefused)));
}

#[tokio::test]
async fn nobody_at_the_port_means_not_started() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    assert_unreachable(ask(port).await);
}

#[tokio::test]
async fn whoever_hangs_up_or_does_not_speak_adb_means_not_started() {
    let (port, _serving) = listen(drop);
    assert_unreachable(ask(port).await);

    let (port, _serving) = listen(|mut socket| {
        use std::io::Write;
        // The client may already be gone.
        socket.write_all(&[b'x'; 64]).ok();
    });
    assert_unreachable(ask(port).await);
}

/// With the clock stopped, the limit passes as soon as there is nothing else to do.
#[tokio::test(start_paused = true)]
async fn silence_before_the_handshake_means_not_started() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    assert_unreachable(ask(listener.local_addr().unwrap().port()).await);
}

fn assert_unreachable(result: Result<Output, RunError>) {
    let Err(RunError::NotStarted(Obstacle::Unreachable(_))) = result else {
        panic!("{result:?}");
    };
}

#[tokio::test]
async fn a_program_the_shell_cannot_start_never_ran() {
    for code in [126, 127] {
        let (port, _serving) = phone(Trust::Known, answer(&[], b"not found", code));
        let obstacle = Obstacle::CannotRun("not found".into());
        assert_eq!(ask(port).await, Err(RunError::NotStarted(obstacle)));
    }
}

#[tokio::test]
async fn from_the_request_on_every_failure_is_uncertain() {
    for (case, shell) in [
        ("refused", Shell::RefuseIt),
        ("connection lost", Shell::Vanish),
        ("no exit code", Shell::Forget(b"{\"ok\":1}")),
        ("bad exit code", answer(&[b"{\"ok\":1}"], b"", 1)),
        ("a signal", answer(&[], b"", 129)),
        (
            "exit code of the shell after an answer",
            answer(&[b"{}"], b"", 127),
        ),
    ] {
        let (port, _serving) = phone(Trust::Known, shell);
        let result = ask(port).await;
        let Err(RunError::Unsure(Doubt::Unclear(_))) = result else {
            panic!("{case}: {result:?}");
        };
    }
}

#[tokio::test]
async fn an_answer_that_does_not_come_is_uncertain() {
    let (port, serving) = phone(Trust::Known, Shell::Hang);
    let command = Command::program(PROGRAM, "00").unwrap();
    let limits = Limits {
        time: Duration::from_millis(300),
        ..LIMITS
    };
    let result = run(port, &client_key(), &command, limits).await;
    assert_eq!(result, Err(RunError::Unsure(Doubt::TimedOut)));
    // Giving up closes the connection, which is what tells the phone.
    serving.join().unwrap();
}

#[tokio::test]
async fn the_size_of_the_answer_is_limited() {
    let part = vec![b'a'; 50_000];
    let exact = Shell::Answer {
        stdout: vec![part.clone(); 4],
        stderr: b"",
        code: 0,
    };
    let (port, _serving) = phone(Trust::Known, exact);
    assert_eq!(ask(port).await.unwrap().stdout.len(), LIMITS.stdout);

    let mut stdout = vec![part; 4];
    stdout.push(b"b".to_vec());
    let above = Shell::Answer {
        stdout,
        stderr: b"",
        code: 0,
    };
    let (port, _serving) = phone(Trust::Known, above);
    assert_eq!(ask(port).await, Err(RunError::Unsure(Doubt::TooLarge)));
}

#[tokio::test]
async fn the_permission_is_granted_by_name() {
    let (port, serving) = phone(Trust::Known, answer(&[], b"", 0));
    let key = client_key();
    let granted = grant_secure_settings(port, &key, "dev.hades.heimdall").await;
    assert_eq!(granted, Ok(()));
    let asked = serving.join().unwrap().unwrap();
    assert!(asked.contains("pm grant dev.hades.heimdall android.permission.WRITE_SECURE_SETTINGS"));
}
