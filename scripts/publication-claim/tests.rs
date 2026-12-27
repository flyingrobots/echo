// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use super::*;
use std::sync::{Arc, Barrier};

fn fixture(label: &str) -> Repository {
    let dir = std::env::temp_dir().join(format!("echo-claim-{label}-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    assert!(Command::new("git")
        .args(["init", "--bare", "-q"])
        .arg(&dir)
        .status()
        .unwrap()
        .success());
    let repo = Repository::open(dir).unwrap();
    repo.cas(OPEN, &repo.empty().unwrap(), None).unwrap();
    repo.cas(TARGET, &repo.blob("genesis").unwrap(), None)
        .unwrap();
    repo.cas(CLAIM, &repo.blob("idle").unwrap(), None).unwrap();
    repo
}

#[test]
fn urgent_and_batch_have_one_winner() {
    let repo = fixture("race");
    for round in 0..32 {
        let start = Arc::new(Barrier::new(2));
        let runs = [Route::Urgent, Route::Batch].map(|route| {
            let repo = repo.clone();
            let start = start.clone();
            std::thread::spawn(move || {
                start.wait();
                repo.acquire(route, round * 5, 4)
            })
        });
        let winners: Vec<_> = runs
            .into_iter()
            .filter_map(|h| h.join().unwrap().ok())
            .collect();
        assert_eq!(winners.len(), 1);
        repo.abandon(&winners[0], round * 5 + 1).unwrap();
    }
    println!("32 simultaneous urgent/batch acquisitions, 32 exclusive winners");
}

#[test]
fn expired_executor_and_changed_candidate_cannot_publish() {
    let repo = fixture("expiry");
    let candidate = repo.blob("checked").unwrap();
    let other = repo.blob("other").unwrap();
    let old = repo.acquire(Route::Urgent, 1, 5).unwrap();
    repo.select(&old, 2, &candidate).unwrap();
    assert!(repo.publish(&old, 3, &other).is_err());
    assert!(repo.publish(&old, 6, &candidate).is_err());
    assert!(repo.acquire(Route::Batch, 7, 5).is_err());
    let retry = repo.recover(7, 5).unwrap();
    assert_ne!(old, retry);
    assert!(repo.publish(&old, 8, &candidate).is_err());
    repo.publish(&retry, 8, &candidate).unwrap();
    assert!(repo.acquire(Route::Urgent, 9, 5).is_err());
    repo.settle(&retry, 10).unwrap();
    assert!(repo.publish(&retry, 11, &candidate).is_err());
}

#[test]
fn crash_requires_reconciliation_before_release() {
    let repo = fixture("crash");
    let target = repo.blob("target").unwrap();
    let old = repo.acquire(Route::Batch, 0, 5).unwrap();
    repo.select(&old, 1, &target).unwrap();
    let pr = repo.blob("open publication PR").unwrap();
    repo.cas(OPEN, &pr, Some(&repo.empty().unwrap())).unwrap();
    assert!(repo.recover(6, 4).is_err());
    assert!(repo.publish(&old, 2, &target).is_err());
    repo.cas(OPEN, &repo.empty().unwrap(), Some(&pr)).unwrap();
    let next = repo.recover(6, 4).unwrap();
    repo.publish(&next, 7, &target).unwrap();
    let reopened = Repository::open(repo.root.clone()).unwrap();
    let settlement = reopened.recover(11, 5).unwrap();
    assert!(reopened.publish(&settlement, 12, &target).is_err());
    assert!(reopened.abandon(&settlement, 12).is_err());
    reopened.settle(&settlement, 12).unwrap();
    assert!(reopened.acquire(Route::Batch, 13, 5).is_ok());
}

#[test]
fn recovery_and_in_flight_publication_cannot_both_advance_target() {
    let repo = fixture("race-recovery");
    for round in 0..16 {
        let now = round * 10;
        let candidate = repo.blob(&format!("checked-{round}")).unwrap();
        let old = repo.acquire(Route::Batch, now, 4).unwrap();
        repo.select(&old, now + 1, &candidate).unwrap();
        let barrier = Barrier::new(2);
        let (publication, recovery) = std::thread::scope(|scope| {
            let publish = scope.spawn(|| {
                barrier.wait();
                repo.publish(&old, now + 3, &candidate)
            });
            barrier.wait();
            let recover = repo.recover(now + 4, 4);
            (publish.join().unwrap(), recover)
        });
        let fresh = recovery.or_else(|_| repo.recover(now + 5, 4)).unwrap();
        assert!(repo.publish(&old, now + 6, &candidate).is_err());
        let second = repo.publish(&fresh, now + 6, &candidate);
        assert_ne!(publication.is_ok(), second.is_ok());
        assert_eq!(repo.read(TARGET).unwrap(), candidate);
        repo.settle(&fresh, now + 7).unwrap();
    }
    println!("16 publication/recovery races, exactly one target advance per round");
}

#[test]
fn changed_target_blocks_publication_and_takeover() {
    let repo = fixture("changed");
    let candidate = repo.blob("checked").unwrap();
    let owner = repo.acquire(Route::Batch, 0, 4).unwrap();
    repo.select(&owner, 1, &candidate).unwrap();
    let advance = repo.blob("concurrent target").unwrap();
    repo.cas(TARGET, &advance, Some(&repo.read(TARGET).unwrap()))
        .unwrap();
    assert!(repo.publish(&owner, 2, &candidate).is_err());
    assert!(repo.abandon(&owner, 3).is_err());
    assert!(repo.recover(4, 4).is_err());
    assert_eq!(repo.read(TARGET).unwrap(), advance);
}
