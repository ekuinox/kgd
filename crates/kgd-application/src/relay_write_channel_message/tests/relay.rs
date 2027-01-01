//! 書き込み用チャンネル投稿の転記処理のテスト。

use mockall::predicate::eq;

use kgd_domain::DiaryCalendar;

use crate::ports::MockNotionApi;
use crate::test_support::{entry, text_sync_service, utc};

use super::*;

/// 書き込み用チャンネルの投稿を relay した場合、今日の日報スレッドへ本文と元投稿リンクを付けて
/// 転記し、転記マッピングを記録し、元投稿に ✅ リアクションを付けることを確認する。
#[tokio::test]
async fn relay_syncs_posts_and_records_mapping() {
    let today = utc(2025, 1, 2, 0, 0);
    let mut repo = MockDiaryRepository::new();
    repo.expect_get_by_date()
        .times(1)
        .returning(move |_| Ok(Some(entry(100, today))));
    repo.expect_upsert_relayed_message()
        .withf(|relayed| {
            relayed.source_message_id == 10
                && relayed.thread_id == 100
                && relayed.relayed_message_id == 900
        })
        .times(1)
        .returning(|_| Ok(()));
    let mut gateway = MockDiscordGateway::new();
    gateway
        .expect_send_text()
        .withf(|thread_id, content| {
            *thread_id == 100
                && content.contains("hello")
                && content.contains("https://discord.com/channels/1/500/10")
        })
        .times(1)
        .returning(|_, _| Ok(900));
    gateway
        .expect_add_reaction()
        .with(eq(500u64), eq(10u64), eq("✅"))
        .times(1)
        .returning(|_, _, _| Ok(()));

    let relay = relay_use_case(repo, gateway, text_sync_service(1));
    relay.relay(&message(10, "hello")).await.unwrap();
}

/// 早出しで次の日報日の日報を作ってあれば、深夜の投稿が前日ではなく
/// 早出しした日報スレッドへ転記されることを確認する。
#[tokio::test]
async fn relay_posts_to_early_started_next_day() {
    let calendar = DiaryCalendar::new(chrono_tz::Asia::Tokyo, 7);
    // 2026-08-10 00:12 JST。day_start_hour(7時)より前なので日報日は 2026-08-09
    let now = utc(2026, 8, 9, 15, 12);
    // 2026-08-10 00:00 JST
    let next_day = utc(2026, 8, 9, 15, 0);

    let mut repo = MockDiaryRepository::new();
    repo.expect_get_by_date()
        .with(eq(next_day))
        .times(1)
        .returning(move |_| Ok(Some(entry(400, next_day))));
    repo.expect_upsert_relayed_message()
        .withf(|relayed| relayed.thread_id == 400)
        .times(1)
        .returning(|_| Ok(()));
    let mut gateway = MockDiscordGateway::new();
    gateway
        .expect_send_text()
        .withf(|thread_id, _| *thread_id == 400)
        .times(1)
        .returning(|_, _| Ok(900));
    gateway
        .expect_add_reaction()
        .times(1)
        .returning(|_, _, _| Ok(()));

    let relay = relay_use_case_at(
        now,
        calendar,
        repo,
        MockNotionApi::new(),
        gateway,
        text_sync_service(1),
    );
    relay.relay(&message(10, "hello")).await.unwrap();
}

/// day_start_hour より前（深夜）の投稿が、暦日で前日にあたる日報スレッドへ
/// 転記されることを確認する。
///
/// 一日の始まりを day_start_hour に置いているため、0 時を過ぎただけでは日報日は変わらない。
#[tokio::test]
async fn relay_posts_before_day_start_hour_to_the_same_diary_day() {
    let calendar = DiaryCalendar::new(chrono_tz::Asia::Tokyo, 7);
    // 2026-08-10 00:12 JST。day_start_hour(7時)より前なので日報日は 2026-08-09
    let now = utc(2026, 8, 9, 15, 12);
    // 2026-08-09 00:00 JST
    let diary_day = utc(2026, 8, 8, 15, 0);

    let mut repo = MockDiaryRepository::new();
    // 早出しした日報は無いので、次の日報日は転記先にならない
    repo.expect_get_by_date()
        .with(eq(utc(2026, 8, 9, 15, 0)))
        .times(1)
        .returning(|_| Ok(None));
    repo.expect_get_by_date()
        .with(eq(diary_day))
        .times(1)
        .returning(move |_| Ok(Some(entry(100, diary_day))));
    repo.expect_upsert_relayed_message()
        .times(1)
        .returning(|_| Ok(()));
    let mut gateway = MockDiscordGateway::new();
    gateway
        .expect_send_text()
        .withf(|thread_id, _| *thread_id == 100)
        .times(1)
        .returning(|_, _| Ok(900));
    gateway
        .expect_add_reaction()
        .times(1)
        .returning(|_, _, _| Ok(()));

    let relay = relay_use_case_at(
        now,
        calendar,
        repo,
        MockNotionApi::new(),
        gateway,
        text_sync_service(1),
    );
    relay.relay(&message(10, "hello")).await.unwrap();
}

/// 今日の日報が無い場合、投稿をきっかけに日報を作成し、同じ投稿を新しいスレッドへ
/// 転記することを確認する。
#[tokio::test]
async fn relay_creates_missing_diary_and_relays_the_same_message() {
    let mut repo = MockDiaryRepository::new();
    repo.expect_get_by_date().times(2).returning(|_| Ok(None));
    repo.expect_get_latest_entry()
        .times(1)
        .returning(|| Ok(None));
    repo.expect_insert().times(1).returning(|_| Ok(()));
    repo.expect_upsert_relayed_message()
        .withf(|relayed| relayed.source_message_id == 10 && relayed.thread_id == 400)
        .times(1)
        .returning(|_| Ok(()));
    let mut notion = MockNotionApi::new();
    notion
        .expect_find_diary_page_by_title()
        .times(1)
        .returning(|_| Ok(Some(("p".to_string(), "u".to_string()))));
    let mut gateway = MockDiscordGateway::new();
    gateway
        .expect_create_diary_forum_post()
        .times(1)
        .returning(|_, _, _| Ok(400));
    gateway
        .expect_has_close_and_new_button()
        .times(1)
        .returning(|_, _| Ok(true));
    gateway
        .expect_send_text()
        .withf(|channel_id, content| *channel_id == 500 && content.contains("<#400>"))
        .times(1)
        .returning(|_, _| Ok(901));
    gateway
        .expect_send_text()
        .withf(|channel_id, content| *channel_id == 400 && content.contains("hello"))
        .times(1)
        .returning(|_, _| Ok(900));
    gateway
        .expect_add_reaction()
        .times(1)
        .returning(|_, _, _| Ok(()));

    let relay = relay_use_case_at(
        utc(2025, 1, 2, 9, 0),
        DiaryCalendar::new(chrono_tz::UTC, 8),
        repo,
        notion,
        gateway,
        text_sync_service(1),
    );
    relay.relay(&message(10, "hello")).await.unwrap();
}

/// 日報の自動作成に失敗した場合、転記せずに、転記できなかったことと原因を投稿ごとに
/// 書き込み用チャンネルへ知らせることを確認する。
#[tokio::test]
async fn relay_notifies_every_message_when_creation_failed() {
    let mut repo = MockDiaryRepository::new();
    repo.expect_get_by_date().returning(|_| Ok(None));
    repo.expect_get_latest_entry().returning(|| Ok(None));
    repo.expect_insert().times(0);
    repo.expect_upsert_relayed_message().times(0);
    let mut notion = MockNotionApi::new();
    notion
        .expect_find_diary_page_by_title()
        .times(2)
        .returning(|_| Err(anyhow::anyhow!("notion is down")));
    let mut gateway = MockDiscordGateway::new();
    gateway.expect_create_diary_forum_post().times(0);
    gateway
        .expect_send_text()
        .withf(|channel_id, content| {
            *channel_id == 500
                && content.contains("転記されていません")
                && content.contains("投稿し直して")
                && content.contains("Notion ページの検索に失敗しました")
        })
        .times(2)
        .returning(|_, _| Ok(901));

    let relay = relay_use_case_at(
        utc(2025, 1, 2, 9, 0),
        DiaryCalendar::new(chrono_tz::UTC, 8),
        repo,
        notion,
        gateway,
        text_sync_service(0),
    );
    assert!(relay.relay(&message(10, "hello")).await.is_err());
    assert!(relay.relay(&message(11, "world")).await.is_err());
}

/// 本文も添付も無い投稿では、日報を探すことも作ることもせず、転記もしないことを確認する。
#[tokio::test]
async fn relay_ignores_empty_message_without_creating_diary() {
    let mut repo = MockDiaryRepository::new();
    repo.expect_get_by_date().times(0);
    repo.expect_upsert_relayed_message().times(0);
    let mut gateway = MockDiscordGateway::new();
    gateway.expect_create_diary_forum_post().times(0);
    gateway.expect_send_text().times(0);

    let relay = relay_use_case(repo, gateway, text_sync_service(0));
    relay.relay(&message(10, "")).await.unwrap();
}
