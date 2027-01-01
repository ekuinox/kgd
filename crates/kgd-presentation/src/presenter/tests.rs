use chrono::{NaiveDate, Utc};
use macaddr::MacAddr6;

use kgd_domain::DiaryEntry;

use super::*;

/// WakeOutcome::Sent を渡すと、サーバー名と MAC アドレスを含む送信完了メッセージが
/// Some で整形されることを確認する。
#[test]
fn present_wake_outcome_formats_sent_message() {
    let outcome = WakeOutcome::Sent {
        name: "nas".to_string(),
        mac_address: MacAddr6::new(0, 0x11, 0x22, 0x33, 0x44, 0x55),
    };
    assert_eq!(
        present_wake_outcome(&outcome),
        Some("Sent WOL packet to nas (00:11:22:33:44:55)".to_string())
    );
}

/// WakeOutcome::ServerNotFound を渡すと、表示メッセージなし (None) になることを確認する。
#[test]
fn present_wake_outcome_returns_none_for_not_found() {
    assert_eq!(present_wake_outcome(&WakeOutcome::ServerNotFound), None);
}

/// サーバー一覧を渡すと、タイトル・各サーバーをフィールド化 (IP と説明を含む)・
/// 総数を示すフッターを持つ表示仕様が組み立てられることを確認する。
#[test]
fn present_servers_builds_fields_and_footer() {
    let servers = vec![ServerTarget {
        name: "nas".to_string(),
        mac_address: MacAddr6::new(0, 0x11, 0x22, 0x33, 0x44, 0x55),
        ip_address: "192.168.1.10".to_string(),
        description: "storage".to_string(),
    }];
    let spec = present_servers(&servers);

    assert_eq!(spec.title, "Configured Servers");
    assert_eq!(spec.fields.len(), 1);
    assert_eq!(spec.fields[0].name, "nas");
    assert!(spec.fields[0].value.contains("192.168.1.10"));
    assert!(spec.fields[0].value.contains("storage"));
    assert_eq!(spec.footer, Some("Total: 1 server(s)".to_string()));
}

/// オンライン/オフラインのステータスと更新間隔を渡すと、各フィールドが
/// "Online"/"Offline" に整形され、フッターに更新間隔が表示されることを確認する。
#[test]
fn present_server_status_marks_online_and_offline() {
    let statuses = vec![
        ServerStatus {
            name: "a".to_string(),
            online: true,
        },
        ServerStatus {
            name: "b".to_string(),
            online: false,
        },
    ];
    let spec = present_server_status(&statuses, Duration::from_secs(300));

    assert_eq!(spec.fields[0].value, "Online");
    assert_eq!(spec.fields[1].value, "Offline");
    assert_eq!(spec.footer, Some("Updated every 5m".to_string()));
}

/// DiaryCreateOutcome の各バリアント (Reopened / ExistsButNotReopened / Created) を渡すと、
/// それぞれに応じたメッセージ (スレッド参照や作成ページ URL を含む) に整形されることを確認する。
#[test]
fn present_diary_create_outcome_formats_each_variant() {
    assert_eq!(
        present_diary_create_outcome(&DiaryCreateOutcome::Reopened { thread_id: 1 }),
        "今日の日報を再開しました: <#1>"
    );
    assert_eq!(
        present_diary_create_outcome(&DiaryCreateOutcome::ExistsButNotReopened { thread_id: 2 }),
        "今日の日報は既にありますが、再開はできません: <#2>"
    );
    let created = present_diary_create_outcome(&DiaryCreateOutcome::Created {
        thread_id: 3,
        page_url: "https://notion.example/x".to_string(),
        reused_page: false,
    });
    assert!(created.contains("日報を作成しました"));
    assert!(created.contains("<#3>"));
    assert!(created.contains("https://notion.example/x"));
}

/// 日報が見つかったとき、日報日・スレッドへのリンク・Notion ページの URL を返すことを確認する。
#[test]
fn present_diary_link_formats_found_entry() {
    let date = NaiveDate::from_ymd_opt(2026, 9, 28).unwrap();
    let entry = DiaryEntry {
        thread_id: 100,
        page_id: "page".to_string(),
        page_url: "https://notion.example/page".to_string(),
        date: Utc::now(),
        created_at: Utc::now(),
    };

    assert_eq!(
        present_diary_link(date, Some(&entry)),
        "2026-09-28 の日報\nスレッド: <#100>\nNotion: https://notion.example/page"
    );
}

/// 日報が見つからないとき、その日の日報が無いことを伝えることを確認する。
#[test]
fn present_diary_link_reports_missing_entry() {
    let date = NaiveDate::from_ymd_opt(2026, 9, 28).unwrap();

    assert_eq!(
        present_diary_link(date, None),
        "2026-09-28 の日報は見つかりませんでした"
    );
}

/// CloseAndNewOutcome を渡すと、Created では何も返さず、AlreadyExists では
/// 既存スレッドへの案内を返すことを確認する。
#[test]
fn present_close_and_new_outcome_guides_to_existing_thread() {
    assert_eq!(
        present_close_and_new_outcome(&CloseAndNewOutcome::Created { thread_id: 7 }),
        None
    );
    assert_eq!(
        present_close_and_new_outcome(&CloseAndNewOutcome::AlreadyExists { thread_id: 7 }),
        Some("今日の最新の日報はこちらです: <#7>".to_string())
    );
}

/// CloseAndNewPrecheck の各バリアントを渡すと、AlreadyLatest・LatestExists・CreationInProgress は
/// 案内メッセージを Some で返し、ReadyToCreate はメッセージなし (None) になることを確認する。
#[test]
fn present_close_and_new_precheck_formats_messages() {
    assert_eq!(
        present_close_and_new_precheck(&CloseAndNewPrecheck::AlreadyLatest),
        Some("このスレッドが今日の最新の日報です".to_string())
    );
    assert_eq!(
        present_close_and_new_precheck(&CloseAndNewPrecheck::LatestExists { thread_id: 5 }),
        Some("今日の最新の日報はこちらです: <#5>".to_string())
    );
    assert_eq!(
        present_close_and_new_precheck(&CloseAndNewPrecheck::CreationInProgress),
        Some(
            "日報スレッドを作成しています。少し待ってから最新の日報を確認してください".to_string()
        )
    );
    assert_eq!(
        present_close_and_new_precheck(&CloseAndNewPrecheck::ReadyToCreate),
        None
    );
}

/// 失敗理由を渡すと、再実行を促す文言と原因を含むメッセージになることを確認する。
#[test]
fn present_close_and_new_failure_includes_reason_and_retry_guidance() {
    let message = present_close_and_new_failure("Notion ページの作成に失敗しました");

    assert!(message.contains("日報スレッドの作成に失敗しました"));
    assert!(message.contains("もう一度ボタンを押してください"));
    assert!(message.contains("Notion ページの作成に失敗しました"));
}
