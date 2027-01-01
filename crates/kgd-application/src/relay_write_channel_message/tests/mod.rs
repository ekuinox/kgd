//! RelayWriteChannelMessageUseCase の単体テスト（共有ヘルパ）。

use chrono::{DateTime, Utc};

use kgd_domain::DiaryCalendar;

use crate::DiaryLifecycleSettings;
use crate::ports::{MockDiaryRepository, MockDiscordGateway, MockNotionApi};
use crate::test_support::{fixed_clock, utc};

use super::*;

mod edits;
mod relay;
mod worker;

fn message(message_id: u64, content: &str) -> SyncMessage {
    SyncMessage {
        message_id,
        channel_id: 500,
        guild_id: Some(1),
        content: content.to_string(),
        is_bot: false,
        attachments: vec![],
    }
}

/// 日報の自動作成が起きない前提の転記ユースケースを作る。
fn relay_use_case(
    repo: MockDiaryRepository,
    gateway: MockDiscordGateway,
    sync: Arc<SyncDiaryMessageUseCase>,
) -> RelayWriteChannelMessageUseCase {
    relay_use_case_at(
        utc(2025, 1, 2, 9, 0),
        DiaryCalendar::new(chrono_tz::UTC, 0),
        repo,
        MockNotionApi::new(),
        gateway,
        sync,
    )
}

/// 時刻とカレンダー、日報作成に使う Notion を指定して転記ユースケースを作る。
fn relay_use_case_at(
    now: DateTime<Utc>,
    calendar: DiaryCalendar,
    repo: MockDiaryRepository,
    notion: MockNotionApi,
    gateway: MockDiscordGateway,
    sync: Arc<SyncDiaryMessageUseCase>,
) -> RelayWriteChannelMessageUseCase {
    let repo: Arc<dyn DiaryRepository> = Arc::new(repo);
    let gateway: Arc<dyn DiscordGateway> = Arc::new(gateway);
    let lifecycle = Arc::new(ManageDiaryLifecycleUseCase::new(
        repo.clone(),
        Arc::new(notion),
        gateway.clone(),
        Arc::new(fixed_clock(now)),
        DiaryLifecycleSettings {
            calendar,
            forum_channel_id: 555,
            write_channel_id: 500,
        },
    ));
    RelayWriteChannelMessageUseCase::new(
        repo,
        gateway,
        lifecycle,
        sync,
        RelaySettings {
            sync_reaction: "✅".to_string(),
        },
    )
}
