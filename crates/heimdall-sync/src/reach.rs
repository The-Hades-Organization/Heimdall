//! Finds the other phone and opens an encrypted connection to it.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::inner::{Inner, Limits};
use crate::secure::{self, Connection, Fault, Wire};
use crate::store::{Identity, Key};
use crate::wire::{Hello, VERSION};
use crate::{Phone, Result, messages};

/// Attempts at once, since the list comes from outside.
const MAX_ATTEMPTS: usize = 12;

/// Who to look for, and with what to prove that this phone may talk to it.
pub struct Target {
    pub key: Key,
    /// Only when accepting an invitation.
    pub secret: Option<Key>,
    pub addresses: Vec<SocketAddr>,
}

#[derive(Debug)]
pub enum Unreached {
    Nowhere,
    /// Something answered, and was not the target or did not accept this phone.
    Refused,
    /// Android could not look for it.
    Failed(String),
}

impl<P: Phone> Inner<P> {
    /// Tries every address known, and those that Android finds for `id`.
    pub async fn reach(
        &self,
        target: Target,
        id: Option<&str>,
    ) -> std::result::Result<(Connection, SocketAddr), Unreached> {
        let search = async {
            match id {
                Some(id) => timeout(self.limits.search, self.phone.find(id))
                    .await
                    .unwrap_or(Ok(Vec::new())),
                None => Ok(Vec::new()),
            }
        };
        reach(&self.identity, &self.limits, target, search).await
    }

    /// The first exchange, once each side knows who the other is.
    pub async fn introduce(&self, connection: &mut Connection) -> Wire<Result<Hello>> {
        introduce(connection, &self.hello()).await
    }

    /// The same, for the side that answers.
    pub async fn be_introduced(&self, connection: &mut Connection) -> Wire<Hello> {
        let hello = connection.receive().await?;
        if let Err(message) = check(&hello) {
            // The other phone tells the person, from this answer.
            connection.send(&self.hello()).await?;
            eprintln!("{message}");
            return Err(Fault::Garbled("version"));
        }
        Ok(hello)
    }
}

/// Tries every address of `target` at once, and those that `search` finds as soon as they
/// are known. The first to prove its key wins.
pub async fn reach(
    identity: &Identity,
    limits: &Limits,
    target: Target,
    search: impl Future<Output = Result<Vec<SocketAddr>>>,
) -> std::result::Result<(Connection, SocketAddr), Unreached> {
    let target = Arc::new(target);
    let mut attempts = JoinSet::new();
    let mut tried = HashSet::new();
    let mut try_all = |attempts: &mut JoinSet<_>, addresses: &[SocketAddr]| {
        for address in addresses.iter().take(MAX_ATTEMPTS) {
            if tried.insert(*address) {
                let identity = identity.clone();
                let limits = (limits.connect, limits.reply);
                attempts.spawn(attempt(*address, target.clone(), identity, limits));
            }
        }
    };
    try_all(&mut attempts, &target.addresses);

    let mut search = std::pin::pin!(search);
    let mut is_searching = true;
    let mut unreached = Unreached::Nowhere;
    loop {
        tokio::select! {
            found = &mut search, if is_searching => {
                is_searching = false;
                match found {
                    Ok(addresses) => try_all(&mut attempts, &addresses),
                    Err(message) => unreached = Unreached::Failed(message),
                }
            }
            Some(result) = attempts.join_next() => match result {
                Ok(Ok(reached)) => return Ok(reached),
                Ok(Err(Unreached::Nowhere)) => {}
                Ok(Err(other)) => unreached = other,
                Err(error) => eprintln!("attempt: {error}"),
            },
            else => return Err(unreached),
        }
    }
}

pub async fn introduce(connection: &mut Connection, me: &Hello) -> Wire<Result<Hello>> {
    connection.send(me).await?;
    let hello = connection.receive().await?;
    Ok(check(&hello).map(|()| hello))
}

fn check(hello: &Hello) -> Result<()> {
    if hello.version == VERSION {
        Ok(())
    } else {
        Err(messages::OUTDATED.into())
    }
}

async fn attempt(
    address: SocketAddr,
    target: Arc<Target>,
    identity: Identity,
    (to_connect, to_reply): (Duration, Duration),
) -> std::result::Result<(Connection, SocketAddr), Unreached> {
    let stream = timeout(to_connect, TcpStream::connect(address))
        .await
        .map_err(|_| Unreached::Nowhere)?
        .map_err(|_| Unreached::Nowhere)?;
    let handshake = secure::connect(
        stream,
        &identity,
        &target.key,
        target.secret.as_ref(),
        to_reply,
    );
    let connection = timeout(to_connect, handshake)
        .await
        .map_err(|_| Unreached::Refused)?
        .map_err(|_| Unreached::Refused)?;
    Ok((connection, address))
}
