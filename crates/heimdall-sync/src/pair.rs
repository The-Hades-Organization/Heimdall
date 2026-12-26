//! Pairing, on the phone that shows the code and on the one that reads it.

use std::sync::Arc;

use heimdall_types::{Invitation, LinkState, Peer};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::inner::Inner;
use crate::qr::{self, Ticket};
use crate::reach::{Target, Unreached};
use crate::secure::{Fault, Wire, answer_pairing, random};
use crate::store::Paired;
use crate::{Phone, Result, messages};

impl<P: Phone> Inner<P> {
    /// `port` is where this phone already listens.
    pub async fn invite(&self, port: u16) -> Result<Invitation> {
        let addresses = timeout(self.limits.search, self.phone.addresses())
            .await
            .unwrap_or_else(|_| Err(messages::NO_NETWORK.into()))?;
        let secret = random()?;
        let ticket = Ticket::new(self.identity.public, secret, addresses, port)
            .ok_or(messages::NO_NETWORK)?;
        let qr_svg = qr::svg(&ticket.text()).ok_or(messages::NO_NETWORK)?;
        let expires_at = self.invitations.open(secret, port, self.limits.invitation);
        Ok(Invitation { qr_svg, expires_at })
    }

    /// Answers a phone that says it read the code. Without a valid invitation it
    /// just hangs up, which the other one explains to the person.
    pub async fn pair(&self, stream: TcpStream) -> Wire<()> {
        let Some(secret) = self.invitations.secret() else {
            return Ok(());
        };
        let limit = self.limits.reply;
        let mut connection = answer_pairing(stream, &self.identity, &secret, limit).await?;
        let hello = self.be_introduced(&mut connection).await?;
        let (paired, _) = self
            .describe(&connection, &hello)
            .ok_or(Fault::Garbled("introduction"))?;
        let Some(outcome) = self.invitations.take(&secret) else {
            return Ok(());
        };
        let peer = paired.peer();
        let result = self.set_paired(Some(paired)).map(|()| peer);
        let sent = match &result {
            Ok(_) => connection.send(&self.hello()).await,
            // Hangs up, so that the other does not think it is paired.
            Err(_) => Ok(()),
        };
        outcome.send_replace(Some(result));
        sent?;
        if let Err(message) = self.announce().await {
            eprintln!("announce: {message}");
        }
        Ok(())
    }

    pub async fn accept(self: &Arc<Self>, text: &str) -> Result<Peer> {
        let ticket = Ticket::parse(text).ok_or(messages::NOT_AN_INVITATION)?;
        if ticket.key == self.identity.public {
            return Err(messages::OWN_INVITATION.into());
        }
        self.phone.show(LinkState::Searching);
        let paired = self.or_cancel(self.use_ticket(ticket)).await;
        self.phone.show(LinkState::Idle);
        let paired = paired?;
        let peer = paired.peer();
        self.set_paired(Some(paired))?;
        Ok(peer)
    }

    async fn use_ticket(&self, ticket: Ticket) -> Result<Paired> {
        let target = Target {
            key: ticket.key,
            secret: Some(ticket.secret),
            addresses: ticket.addresses,
        };
        let reached = self.reach(target, None).await;
        let (mut connection, address) = reached.map_err(|unreached| match unreached {
            Unreached::Nowhere => messages::INVITER_NOT_FOUND.into(),
            Unreached::Refused => messages::INVITATION_REFUSED.into(),
            Unreached::Failed(message) => message,
        })?;
        let hello = self.introduce(&mut connection).await;
        let hello = hello.map_err(|fault| match fault {
            Fault::Lost => messages::INVITATION_REFUSED,
            Fault::Garbled(_) => fault.message(),
        })??;
        let (paired, _) = self
            .describe(&connection, &hello)
            .ok_or(messages::DISCONNECTED)?;
        Ok(Paired {
            addresses: vec![address],
            ..paired
        })
    }
}
