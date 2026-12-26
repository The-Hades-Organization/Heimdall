//! Whole phones talking over the loopback, with only Android and the saves
//! replaced.

mod cuts;
mod hostile;
mod pairing;
mod phone;
mod syncing;

use heimdall_types::{Comparison, Plan, Verdict};

use self::phone::{Handset, WORLD};
use crate::inner::Limits;

/// Two phones already paired: Ana showed the code and Bia read it.
async fn pair() -> (Handset, Handset) {
    let (ana, bia) = (Handset::new("Ana"), Handset::new("Bia"));
    ana.pair_with(&bia).await;
    (ana, bia)
}

/// Both with the same version, already synced.
async fn synced_pair() -> (Handset, Handset) {
    let (ana, bia) = pair().await;
    ana.play(WORLD, "one");
    bia.play(WORLD, "one");
    assert_eq!(verdict(&ana.link.compare().await.unwrap()), Verdict::Same);
    (ana, bia)
}

fn verdict(plan: &Plan) -> Verdict {
    let [Comparison { verdict, .. }] = plan.comparisons.as_slice() else {
        panic!("one save expected: {plan:?}");
    };
    *verdict
}

fn limits() -> Limits {
    Limits::default()
}

/// Tauri only runs commands that can move between threads.
#[test]
fn every_operation_can_move_between_threads() {
    fn assert_send(_: impl Send) {}
    let ana = Handset::new("Ana");
    let link = &ana.link;
    assert_send(link.resume());
    assert_send(link.pause());
    assert_send(link.invite());
    assert_send(link.wait_for_peer());
    assert_send(link.accept(""));
    assert_send(link.compare());
    assert_send(link.sync("", &[]));
}
