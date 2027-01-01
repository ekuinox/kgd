//! 投稿をきっかけにした日報の自動作成（ensure_current_entry）のテスト。

use std::sync::Mutex as StdMutex;

use mockall::predicate::eq;

use kgd_domain::ThreadState;

use crate::test_support::{entry, fixed_clock, utc};

use super::*;

/// スレッドの状態を作る。
fn thread_state(closed: bool) -> ThreadState {
    ThreadState {
        is_public_thread: true,
        archived: closed,
        locked: closed,
    }
}

/// 指定したタイトルのページを返す Notion のモックを作る。
fn notion_with_page(title: &'static str) -> MockNotionApi {
    let mut notion = MockNotionApi::new();
    notion
        .expect_find_diary_page_by_title()
        .with(eq(title))
        .times(1)
        .returning(|_| Ok(Some(("p".to_string(), "u".to_string()))));
    notion
}

/// スレッド 400 を一度だけ作る Discord のモックを作る。
fn gateway_creating_thread() -> MockDiscordGateway {
    let mut gateway = MockDiscordGateway::new();
    gateway
        .expect_create_diary_forum_post()
        .times(1)
        .returning(|_, _, _| Ok(400));
    gateway
        .expect_has_close_and_new_button()
        .returning(|_, _| Ok(true));
    gateway
}

/// 今日の日報があればそれを返し、何も作らずクローズもしないことを確認する。
#[tokio::test]
async fn returns_existing_entry() {
    let today = utc(2025, 1, 2, 0, 0);
    let mut repo = MockDiaryRepository::new();
    repo.expect_get_by_date()
        .with(eq(today))
        .times(1)
        .returning(move |_| Ok(Some(entry(100, today))));

    let l = lifecycle(
        repo,
        MockNotionApi::new(),
        MockDiscordGateway::new(),
        fixed_clock(utc(2025, 1, 2, 9, 0)),
    );

    assert_eq!(l.ensure_current_entry().await.unwrap().thread_id, 100);
}

/// 今日の日報が無ければ作成し、書き込み用チャンネルへ案内して、
/// 開いたままの前の日報スレッドをクローズすることを確認する。
#[tokio::test]
async fn creates_entry_and_closes_previous_thread() {
    let mut repo = MockDiaryRepository::new();
    repo.expect_get_by_date().returning(|_| Ok(None));
    repo.expect_get_latest_entry()
        .times(1)
        .returning(|| Ok(Some(entry(100, utc(2025, 1, 1, 0, 0)))));
    repo.expect_insert()
        .withf(|entry| entry.thread_id == 400 && entry.date == utc(2025, 1, 2, 0, 0))
        .times(1)
        .returning(|_| Ok(()));
    let mut gateway = gateway_creating_thread();
    gateway
        .expect_send_text()
        .withf(|channel_id, content| *channel_id == 500 && content.contains("<#400>"))
        .times(1)
        .returning(|_, _| Ok(901));
    gateway
        .expect_thread_state()
        .with(eq(100u64))
        .times(1)
        .returning(|_| Ok(Some(thread_state(false))));
    gateway
        .expect_close_thread()
        .with(eq(100u64))
        .times(1)
        .returning(|_| Ok(()));

    let l = lifecycle(
        repo,
        notion_with_page("2025-01-02"),
        gateway,
        fixed_clock(utc(2025, 1, 2, 9, 0)),
    );

    assert_eq!(l.ensure_current_entry().await.unwrap().thread_id, 400);
}

/// 一日の始まりより前の投稿では、次の日報日を早出しせず、今の日報日の日付で
/// 作ることを確認する。
#[tokio::test]
async fn does_not_start_the_next_day_early() {
    let mut repo = MockDiaryRepository::new();
    repo.expect_get_by_date().returning(|_| Ok(None));
    repo.expect_get_latest_entry()
        .times(1)
        .returning(|| Ok(None));
    repo.expect_insert()
        .withf(|entry| entry.date == utc(2025, 1, 1, 0, 0))
        .times(1)
        .returning(|_| Ok(()));
    let mut gateway = gateway_creating_thread();
    gateway
        .expect_send_text()
        .times(1)
        .returning(|_, _| Ok(901));

    let l = lifecycle_with(
        DiaryCalendar::new(chrono_tz::UTC, 9),
        repo,
        notion_with_page("2025-01-01"),
        gateway,
        fixed_clock(utc(2025, 1, 2, 3, 0)),
    );

    l.ensure_current_entry().await.unwrap();
}

/// 前の日報スレッドが既にクローズ済みなら、クローズし直さないことを確認する。
#[tokio::test]
async fn leaves_already_closed_previous_thread() {
    let mut repo = MockDiaryRepository::new();
    repo.expect_get_by_date().returning(|_| Ok(None));
    repo.expect_get_latest_entry()
        .returning(|| Ok(Some(entry(100, utc(2025, 1, 1, 0, 0)))));
    repo.expect_insert().times(1).returning(|_| Ok(()));
    let mut gateway = gateway_creating_thread();
    gateway.expect_send_text().returning(|_, _| Ok(901));
    gateway
        .expect_thread_state()
        .times(1)
        .returning(|_| Ok(Some(thread_state(true))));
    gateway.expect_close_thread().times(0);

    let l = lifecycle(
        repo,
        notion_with_page("2025-01-02"),
        gateway,
        fixed_clock(utc(2025, 1, 2, 9, 0)),
    );

    l.ensure_current_entry().await.unwrap();
}

/// 日報を登録したあとのボタン確認、案内、クローズが失敗しても、作成した日報を返すことを確認する。
///
/// ここで失敗を返すと、日報は作れているのに投稿が転記されなくなるため。
#[tokio::test]
async fn returns_entry_even_if_follow_up_steps_fail() {
    let mut repo = MockDiaryRepository::new();
    repo.expect_get_by_date().returning(|_| Ok(None));
    repo.expect_get_latest_entry()
        .returning(|| Ok(Some(entry(100, utc(2025, 1, 1, 0, 0)))));
    repo.expect_insert().times(1).returning(|_| Ok(()));
    let mut gateway = MockDiscordGateway::new();
    gateway
        .expect_create_diary_forum_post()
        .times(1)
        .returning(|_, _, _| Ok(400));
    gateway
        .expect_has_close_and_new_button()
        .times(1)
        .returning(|_, _| Err(anyhow::anyhow!("failed to inspect")));
    gateway
        .expect_send_text()
        .times(1)
        .returning(|_, _| Err(anyhow::anyhow!("failed to send")));
    gateway
        .expect_thread_state()
        .returning(|_| Ok(Some(thread_state(false))));
    gateway
        .expect_close_thread()
        .times(1)
        .returning(|_| Err(anyhow::anyhow!("failed to close")));

    let l = lifecycle(
        repo,
        notion_with_page("2025-01-02"),
        gateway,
        fixed_clock(utc(2025, 1, 2, 9, 0)),
    );

    assert_eq!(l.ensure_current_entry().await.unwrap().thread_id, 400);
}

/// 投稿による自動作成とボタンの押下が並行しても、作られる日報は一つだけで、
/// 投稿側は必ずその日報を受け取ることを確認する。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn serializes_with_button_press() {
    // 先に作成した側が insert するまでは get_by_date が None を返す状況を再現する
    let stored: Arc<StdMutex<Option<DiaryEntry>>> = Arc::new(StdMutex::new(None));

    let mut repo = MockDiaryRepository::new();
    let stored_for_get = Arc::clone(&stored);
    repo.expect_get_by_date()
        .returning(move |_| Ok(stored_for_get.lock().unwrap().clone()));
    repo.expect_get_latest_entry()
        .returning(|| Ok(Some(entry(100, utc(2025, 1, 1, 0, 0)))));
    let stored_for_insert = Arc::clone(&stored);
    repo.expect_insert().times(1).returning(move |entry| {
        *stored_for_insert.lock().unwrap() = Some(entry.clone());
        Ok(())
    });
    let mut gateway = MockDiscordGateway::new();
    gateway
        .expect_create_diary_forum_post()
        .times(1)
        .returning(|_, _, _| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            Ok(400)
        });
    gateway
        .expect_has_close_and_new_button()
        .returning(|_, _| Ok(true));
    gateway.expect_send_text().returning(|_, _| Ok(901));
    gateway
        .expect_thread_state()
        .returning(|_| Ok(Some(thread_state(false))));
    gateway.expect_close_thread().times(1).returning(|_| Ok(()));

    let l = Arc::new(lifecycle(
        repo,
        notion_with_page("2025-01-02"),
        gateway,
        fixed_clock(utc(2025, 1, 2, 9, 0)),
    ));

    let post = tokio::spawn({
        let l = Arc::clone(&l);
        async move { l.ensure_current_entry().await.unwrap() }
    });
    let press = tokio::spawn({
        let l = Arc::clone(&l);
        async move { l.close_and_create_new(100).await.unwrap() }
    });

    assert_eq!(post.await.unwrap().thread_id, 400);
    press.await.unwrap();
}
