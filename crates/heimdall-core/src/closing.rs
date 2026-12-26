//! Closes a game that the person asked to close.

use std::io;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use heimdall_types::Game;

use crate::backup::processes::Processes;
use crate::log;

/// For the command and for the processes to go away, each.
const PATIENCE: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_millis(100);

/// Stops the game and makes sure that it is gone, which a closed one already is. What was
/// not saved in it is lost, so only the person may ask for this. The error is ready for
/// the person to read.
pub fn close(game: Game) -> Result<(), String> {
    let processes = Processes::system();
    let is_running = || processes.is_running(game.package());
    close_with(game, is_running, || force_stop(game), PATIENCE)
}

fn close_with(
    game: Game,
    is_running: impl Fn() -> io::Result<bool>,
    stop: impl FnOnce() -> io::Result<()>,
    patience: Duration,
) -> Result<(), String> {
    let name = game.name();
    let unknown = |error: io::Error| {
        log(&format!("close: {error}"));
        format!("Não deu para confirmar que o {name} fechou.")
    };
    if !is_running().map_err(unknown)? {
        return Ok(());
    }
    // Whatever the command says, what counts is whether the game is gone.
    if let Err(error) = stop() {
        log(&format!("close: {error}"));
    }
    let deadline = Instant::now() + patience;
    while is_running().map_err(unknown)? {
        if Instant::now() >= deadline {
            return Err(format!(
                "O {name} continua aberto. Nas informações do jogo, toque em Forçar parada."
            ));
        }
        sleep(PAUSE.min(patience));
    }
    Ok(())
}

/// The arguments go straight to the program, and the package comes from the enum.
fn force_stop(game: Game) -> io::Result<()> {
    let mut command = Command::new("/system/bin/am");
    command.args(["force-stop", game.package()]);
    run(&mut command, PATIENCE)
}

/// Kills the command if it takes longer than `patience`.
fn run(command: &mut Command, patience: Duration) -> io::Result<()> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + patience;
    loop {
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(io::Error::other(format!("force-stop: {status}")))
            };
        }
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            return Err(io::ErrorKind::TimedOut.into());
        }
        sleep(PAUSE.min(patience));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const SHORT: Duration = Duration::from_millis(20);

    #[test]
    fn an_open_game_is_stopped_and_waited_for() {
        let looks_left = Cell::new(None);
        let is_running = || {
            Ok(match looks_left.get() {
                None => true,
                Some(0) => false,
                Some(n) => {
                    looks_left.set(Some(n - 1));
                    true
                }
            })
        };
        let stop = || {
            looks_left.set(Some(2));
            Ok(())
        };
        let closed = close_with(Game::Terraria, is_running, stop, Duration::from_secs(5));
        assert_eq!(closed, Ok(()));
        assert_eq!(looks_left.get(), Some(0));
    }

    #[test]
    fn a_closed_game_is_left_alone() {
        let stop = || panic!("nothing to stop");
        let closed = close_with(Game::Stardew, || Ok(false), stop, SHORT);
        assert_eq!(closed, Ok(()));
    }

    #[test]
    fn a_game_that_stays_open_is_an_error() {
        for stopped in [Ok(()), Err(io::Error::other("refused"))] {
            let error = close_with(Game::Terraria, || Ok(true), || stopped, SHORT).unwrap_err();
            assert!(error.contains("O Terraria continua aberto"), "{error}");
        }
    }

    #[test]
    fn a_game_that_cannot_be_seen_is_not_taken_for_closed() {
        let hidden = || Err(io::Error::other("hidden"));
        let error = close_with(Game::Terraria, hidden, || Ok(()), SHORT).unwrap_err();
        assert!(error.contains("Não deu para confirmar"), "{error}");
    }

    #[test]
    fn a_command_that_hangs_is_cut_short() {
        let started = Instant::now();
        let error = run(Command::new("sleep").arg("30"), SHORT).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
