//! 書き込み用チャンネルへの投稿を今日の日報スレッドへ転記するユースケース。

use std::sync::Arc;

use anyhow::{Context as _, Result};
use tracing::{error, info};

use kgd_domain::{RelayedMessage, SyncMessage, build_relay_content};

use super::{
    ManageDiaryLifecycleUseCase, SyncDiaryMessageUseCase,
    ports::{DiaryRepository, DiscordGateway},
};

mod edits;
mod worker;

pub use worker::{WriteChannelEvent, run_relay_worker};

/// 転記ユースケースの設定。
#[derive(Debug, Clone)]
pub struct RelaySettings {
    /// 同期成功時にメッセージに付けるリアクション絵文字
    pub sync_reaction: String,
}

/// 書き込み用チャンネルへの投稿を今日の日報スレッドへ転記するユースケース。
pub struct RelayWriteChannelMessageUseCase {
    /// 日報リポジトリポート
    repo: Arc<dyn DiaryRepository>,
    /// Discord ゲートウェイポート
    gateway: Arc<dyn DiscordGateway>,
    /// 日報ライフサイクルユースケース。今日の日報が無いときの自動作成に使う
    lifecycle: Arc<ManageDiaryLifecycleUseCase>,
    /// メッセージ同期ユースケース
    sync: Arc<SyncDiaryMessageUseCase>,
    /// 転記設定
    settings: RelaySettings,
}

impl RelayWriteChannelMessageUseCase {
    /// 新しい RelayWriteChannelMessageUseCase を作成する。
    pub fn new(
        repo: Arc<dyn DiaryRepository>,
        gateway: Arc<dyn DiscordGateway>,
        lifecycle: Arc<ManageDiaryLifecycleUseCase>,
        sync: Arc<SyncDiaryMessageUseCase>,
        settings: RelaySettings,
    ) -> Self {
        Self {
            repo,
            gateway,
            lifecycle,
            sync,
            settings,
        }
    }

    /// 書き込み用チャンネルへの投稿を処理する。
    ///
    /// メッセージを今日の日報スレッドの Notion ページへ同期し、
    /// 同期に成功したらスレッドへ転記して対応を記録する。
    /// 同期がスキップされた場合（空メッセージなど）は転記も行わない。
    ///
    /// 今日の日報が無い場合は、投稿をきっかけに自動で作成してから転記する。
    /// 作成に失敗した場合は転記できなかったことを書き込み用チャンネルへ通知する。
    ///
    /// 早出しで次の日報日の日報を作ってある場合は、そちらを転記先にする。
    pub async fn relay(&self, message: &SyncMessage) -> Result<()> {
        // 転記するものが無い投稿（スタンプだけなど）をきっかけに日報を作らない
        if message.is_empty() {
            return Ok(());
        }

        let entry = match self.lifecycle.ensure_current_entry().await {
            Ok(entry) => entry,
            Err(error) => {
                self.notify_diary_unavailable(message.channel_id, &error.to_string())
                    .await;
                return Err(error).context("Failed to prepare diary entry for relay");
            }
        };

        let result = self.sync.sync(&entry.page_id, message).await?;
        if !result.synced {
            // 同期対象がない場合は転記もしない
            return Ok(());
        }
        info!(
            thread_id = entry.thread_id,
            message_id = message.message_id,
            blocks = result.block_count,
            "Write channel message synced to Notion"
        );

        // 転記に失敗した場合は Notion ブロックを巻き戻して整合を保つ
        // （対応レコードが無いまま Notion にブロックが残ると、後続の編集・削除が追従できないため）
        let content = build_relay_content(message);
        let relayed_message_id = match self.gateway.send_text(entry.thread_id, &content).await {
            Ok(relayed_message_id) => relayed_message_id,
            Err(error) => {
                if let Err(rollback_error) = self.sync.delete(message.message_id).await {
                    error!(
                        error = %rollback_error,
                        message_id = message.message_id,
                        "Failed to roll back Notion blocks after relay failure"
                    );
                }
                return Err(error).context("Failed to relay message to diary thread");
            }
        };

        self.repo
            .upsert_relayed_message(&RelayedMessage {
                source_message_id: message.message_id,
                thread_id: entry.thread_id,
                relayed_message_id,
            })
            .await?;

        // すべて成功したらリアクションを付ける（失敗は同期の失敗とは扱わない）
        if let Err(error) = self
            .gateway
            .add_reaction(
                message.channel_id,
                message.message_id,
                &self.settings.sync_reaction,
            )
            .await
        {
            error!(error = %error, "Failed to add sync reaction");
        }

        info!(
            thread_id = entry.thread_id,
            message_id = message.message_id,
            relayed_message_id,
            "Write channel message relayed to diary thread"
        );

        Ok(())
    }

    /// 日報を用意できず転記できなかったことを書き込み用チャンネルへ通知する。
    ///
    /// 転記されなかった投稿を後から拾う仕組みは無いため、投稿ごとに必ず知らせる。
    /// 通知自体の失敗はログに残すだけにする。
    async fn notify_diary_unavailable(&self, channel_id: u64, reason: &str) {
        let notice = diary_unavailable_notice(reason);
        if let Err(error) = self.gateway.send_text(channel_id, &notice).await {
            error!(error = %error, channel_id, "Failed to notify unavailable diary entry");
        }
    }
}

/// 日報を用意できず転記できなかったことを知らせるメッセージを組み立てる。
fn diary_unavailable_notice(reason: &str) -> String {
    format!(
        "今日の日報を用意できなかったため、この投稿は転記されていません。時間をおいて投稿し直してください。\n原因: {}",
        reason
    )
}

#[cfg(test)]
mod tests;
