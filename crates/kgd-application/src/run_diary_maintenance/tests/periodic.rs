//! 毎時同期の判定のテスト。

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::test_support::{empty_sync_service, fixed_clock, utc};

use super::*;

/// 早出しの窓では、毎時同期の対象範囲の終端を次の日報日まで広げ、
/// 早出しした日報スレッドも再同期の対象になることを確認する。
#[tokio::test]
async fn recent_thread_sync_covers_early_started_next_day() {
    let mut repo = MockDiaryRepository::new();
    // day_start_hour(8時)より前なので日報日は 1/1。終端は次の日報日 1/2 まで広げる
    repo.expect_get_entries_in_date_range()
        .withf(|start, end| *start == utc(2024, 12, 30, 0, 0) && *end == utc(2025, 1, 2, 0, 0))
        .times(1)
        .returning(|_, _| Ok(vec![]));
    let clock = fixed_clock(utc(2025, 1, 2, 3, 0));

    let m = maintenance(repo, MockDiscordGateway::new(), clock, empty_sync_service());
    m.sync_recent_threads().await.unwrap();
}

/// 早出しの窓の外では、毎時同期の対象範囲が従来どおり今の日報日までであることを確認する。
#[tokio::test]
async fn recent_thread_sync_ends_at_today_outside_early_window() {
    let mut repo = MockDiaryRepository::new();
    repo.expect_get_entries_in_date_range()
        .withf(|start, end| *start == utc(2024, 12, 31, 0, 0) && *end == utc(2025, 1, 2, 0, 0))
        .times(1)
        .returning(|_, _| Ok(vec![]));
    let clock = fixed_clock(utc(2025, 1, 2, 9, 0));

    let m = maintenance(repo, MockDiscordGateway::new(), clock, empty_sync_service());
    m.sync_recent_threads().await.unwrap();
}

/// 毎時同期は初回呼び出しでは現在スロットを記録するだけで同期せず、同一スロットでもスキップし、
/// スロットが変わった時に初めて 1 回だけ同期(get_entries_in_date_range times(1))することを確認する。
#[tokio::test]
async fn hourly_sync_records_only_on_first_call_then_syncs_on_slot_change() {
    let mut repo = MockDiaryRepository::new();
    // スロット切り替え後の 1 回だけ同期が走る
    repo.expect_get_entries_in_date_range()
        .times(1)
        .returning(|_, _| Ok(vec![]));
    let gateway = MockDiscordGateway::new();

    // 1 回目: 10 時（記録のみ）、2 回目: 10 時（同一スロット）、3 回目以降: 11 時（同期）
    let call_count = AtomicUsize::new(0);
    let mut clock = MockClock::new();
    clock.expect_now().returning(move || {
        let i = call_count.fetch_add(1, Ordering::SeqCst);
        if i < 2 {
            utc(2025, 1, 1, 10, 0)
        } else {
            utc(2025, 1, 1, 11, 0)
        }
    });

    let m = maintenance(repo, gateway, clock, empty_sync_service());
    m.check_hourly_sync().await.unwrap(); // 記録のみ
    m.check_hourly_sync().await.unwrap(); // 同一スロット: skip
    m.check_hourly_sync().await.unwrap(); // スロット変化: sync
}
