use std::time::Duration;

use heimdall_types::LinkState;

use super::phone::{Handset, WORLD};
use super::{limits, pair, synced_pair};
use crate::inner::Limits;
use crate::messages;
use crate::store::id_of;

#[tokio::test]
async fn both_know_each_other_after_restarting() {
    let (ana, bia) = pair().await;
    let (ana, bia) = (ana.restart().await, bia.restart().await);
    assert_eq!(ana.link.peer().unwrap().name, "Bia");
    assert_eq!(bia.link.peer().unwrap().name, "Ana");
    let id = id_of(&ana.link.inner.identity.public);
    assert_eq!(bia.link.peer().unwrap().id, id);
    let port = ana.address().port();
    assert_eq!(ana.with(|a| a.announced.clone()), Some((id, port)));
    ana.link.compare().await.unwrap();
    bia.link.compare().await.unwrap();
}

#[tokio::test]
async fn a_code_works_only_once() {
    let (ana, bia, eva) = (
        Handset::new("Ana"),
        Handset::new("Bia"),
        Handset::new("Eva"),
    );
    ana.link.invite().await.unwrap();
    let code = ana.code();
    bia.link.accept(&code).await.unwrap();
    let refused = eva.link.accept(&code).await;
    assert_eq!(refused, Err(messages::INVITATION_REFUSED.into()));
    assert_eq!(eva.link.peer(), None);
    assert_eq!(ana.link.wait_for_peer().await.unwrap().name, "Bia");
    assert_eq!(ana.link.peer().unwrap().name, "Bia");
}

#[tokio::test]
async fn two_phones_reading_at_once_do_not_both_pair() {
    let (ana, bia, eva) = (
        Handset::new("Ana"),
        Handset::new("Bia"),
        Handset::new("Eva"),
    );
    ana.link.invite().await.unwrap();
    let code = ana.code();
    let (first, second) = tokio::join!(bia.link.accept(&code), eva.link.accept(&code));
    assert!(first.is_ok() != second.is_ok());
    let winner = if first.is_ok() { "Bia" } else { "Eva" };
    assert_eq!(ana.link.peer().unwrap().name, winner);
}

#[tokio::test]
async fn an_expired_code_is_refused() {
    let limits = Limits {
        invitation: Duration::ZERO,
        ..limits()
    };
    let (ana, bia) = (Handset::with_limits("Ana", limits), Handset::new("Bia"));
    // The code of an invitation that was valid, shown again when it no longer is.
    let secret = [9; 32];
    let port = ana.link.listen().await.unwrap();
    ana.link
        .inner
        .invitations
        .open(secret, port, Duration::from_secs(60));
    let code = ana.code();
    ana.link
        .inner
        .invitations
        .open(secret, port, Duration::ZERO);
    let refused = bia.link.accept(&code).await;
    assert_eq!(refused, Err(messages::INVITATION_REFUSED.into()));

    ana.link.invite().await.unwrap();
    let waited = ana.link.wait_for_peer().await;
    assert_eq!(waited, Err(messages::INVITATION_EXPIRED.into()));
    assert_eq!(ana.link.peer(), None);
}

#[tokio::test]
async fn a_new_code_ends_the_earlier_one() {
    let (ana, bia) = (Handset::new("Ana"), Handset::new("Bia"));
    ana.link.invite().await.unwrap();
    let old = ana.code();
    let link = ana.link.clone();
    let waiting = tokio::spawn(async move { link.wait_for_peer().await });
    tokio::task::yield_now().await;
    ana.link.invite().await.unwrap();
    let waited = waiting.await.unwrap();
    assert_eq!(waited, Err(messages::INVITATION_REPLACED.into()));
    let refused = bia.link.accept(&old).await;
    assert_eq!(refused, Err(messages::INVITATION_REFUSED.into()));
    bia.link.accept(&ana.code()).await.unwrap();
}

#[tokio::test]
async fn codes_that_are_not_for_this_phone_are_explained() {
    let ana = Handset::new("Ana");
    ana.link.invite().await.unwrap();
    let own = ana.link.accept(&ana.code()).await;
    assert_eq!(own, Err(messages::OWN_INVITATION.into()));
    let other = ana.link.accept("https://example.com").await;
    assert_eq!(other, Err(messages::NOT_AN_INVITATION.into()));
}

#[tokio::test]
async fn an_unreachable_inviter_gets_the_hint_about_the_network() {
    let (ana, bia) = (Handset::new("Ana"), Handset::new("Bia"));
    ana.link.invite().await.unwrap();
    let code = ana.code();
    ana.link.pause().await.await.unwrap();
    let refused = bia.link.accept(&code).await;
    assert_eq!(refused, Err(messages::INVITER_NOT_FOUND.into()));
    // Back on screen, the same code still works.
    ana.link.resume().await.unwrap();
    bia.link.accept(&code).await.unwrap();
}

#[tokio::test]
async fn cancelling_ends_the_invitation_and_the_search() {
    let (ana, bia) = pair().await;
    ana.link.invite().await.unwrap();
    let link = ana.link.clone();
    let waiting = tokio::spawn(async move { link.wait_for_peer().await });
    tokio::task::yield_now().await;
    ana.link.cancel();
    assert!(waiting.await.unwrap().is_err());

    bia.link.pause().await.await.unwrap();
    ana.with(|android| android.is_deaf = true);
    let link = ana.link.clone();
    let comparing = tokio::spawn(async move { link.compare().await });
    let mut states = ana.states.clone();
    states
        .wait_for(|states| states.last() == Some(&LinkState::Searching))
        .await
        .unwrap();
    ana.link.cancel();
    assert_eq!(
        comparing.await.unwrap(),
        Err(messages::CANCELLED.to_owned())
    );
    assert_eq!(ana.states.borrow().last(), Some(&LinkState::Idle));

    // Only what was under way was cancelled.
    ana.with(|android| android.is_deaf = false);
    bia.link.resume().await.unwrap();
    ana.link.compare().await.unwrap();
}

#[tokio::test]
async fn a_stranger_is_refused() {
    let (ana, bia) = synced_pair().await;
    let eva = Handset::new("Eva");
    // Eva knows who Bia is and where, but Bia never paired with her.
    let mut target = ana.link.inner.paired().unwrap();
    target.addresses = vec![bia.address()];
    eva.link.inner.set_paired(Some(target)).unwrap();
    eva.play(WORLD, "evil");
    let refused = eva.link.compare().await;
    assert_eq!(refused, Err(messages::NOT_RECOGNIZED.to_owned()));
    assert_eq!(bia.save(WORLD).as_deref(), Some("one"));
}

#[tokio::test]
async fn a_forgotten_phone_is_refused() {
    let (ana, bia) = synced_pair().await;
    bia.link.forget().unwrap();
    let refused = ana.link.compare().await;
    assert_eq!(refused, Err(messages::NOT_RECOGNIZED.to_owned()));
    let unpaired = bia.link.compare().await;
    assert_eq!(unpaired, Err(messages::NOT_PAIRED.to_owned()));
}
