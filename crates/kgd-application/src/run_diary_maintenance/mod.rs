//! 日報の定期メンテナンス（毎時同期・未同期メッセージ走査）のユースケース。

use std::sync::Arc;

use anyhow::Result;
use tokio::sync::Mutex;
use tracing::{error, info};

use kgd_domain::{DiaryHourlySyncSlot, HourlySyncDecision, SyncMessage, decide_hourly_sync};

use super::{
    SyncDiaryMessageUseCase,
    ports::{Clock, DiaryRepository, DiscordGateway},
};

mod thread_scan;
mod types;

pub use types::{DiaryMaintenanceSettings, DiaryThreadSyncReport};

/// スレッド走査時に 1 回の API 呼び出しで取得するメッセージ数。
const THREAD_SYNC_BATCH_SIZE: u8 = 100;

/// 日報の定期メンテナンスを実行するユースケース。
pub struct RunDiaryMaintenanceUseCase {
    /// 日報リポジトリポート
    repo: Arc<dyn DiaryRepository>,
    /// Discord ゲートウェイポート
    gateway: Arc<dyn DiscordGateway>,
    /// 時刻ポート
    clock: Arc<dyn Clock>,
    /// メッセージ同期ユースケース
    sync: Arc<SyncDiaryMessageUseCase>,
    /// メンテナンス設定
    settings: DiaryMaintenanceSettings,
    /// 毎時同期を最後に試行した時間帯
    last_hourly_sync_slot: Mutex<Option<DiaryHourlySyncSlot>>,
}

impl RunDiaryMaintenanceUseCase {
    /// 新しい RunDiaryMaintenanceUseCase を作成する。
    pub fn new(
        repo: Arc<dyn DiaryRepository>,
        gateway: Arc<dyn DiscordGateway>,
        clock: Arc<dyn Clock>,
        sync: Arc<SyncDiaryMessageUseCase>,
        settings: DiaryMaintenanceSettings,
    ) -> Self {
        Self {
            repo,
            gateway,
            clock,
            sync,
            settings,
            last_hourly_sync_slot: Mutex::new(None),
        }
    }

    /// 毎時の境目で直近 3 日分の日報スレッドを再同期する。
    ///
    /// 起動直後は現在の時間帯だけ記録し、次の時間帯に切り替わるまでは同期しない。
    pub async fn check_hourly_sync(&self) -> Result<()> {
        let current_slot =
            DiaryHourlySyncSlot::from(self.clock.now(), self.settings.calendar.timezone());

        {
            let mut last_hourly_sync_slot = self.last_hourly_sync_slot.lock().await;
            match decide_hourly_sync(*last_hourly_sync_slot, current_slot) {
                // 起動直後は現在の時間帯だけ記録し、次の時間帯から同期を始める。
                HourlySyncDecision::RecordOnly => {
                    *last_hourly_sync_slot = Some(current_slot);
                    return Ok(());
                }
                HourlySyncDecision::Skip => return Ok(()),
                HourlySyncDecision::Sync => {}
            }
        }

        self.sync_recent_threads().await?;
        *self.last_hourly_sync_slot.lock().await = Some(current_slot);

        info!("Hourly diary sync finished");

        Ok(())
    }

    /// 1 件の日報メッセージを Notion に同期し、成功時は同期済みリアクションを付与する。
    ///
    /// # Returns
    /// (同期されたかどうか, 作成されたブロック数)
    pub async fn sync_message_with_reaction(
        &self,
        page_id: &str,
        message: &SyncMessage,
    ) -> Result<(bool, usize)> {
        let result = self.sync.sync(page_id, message).await?;

        if !result.synced {
            return Ok((false, result.block_count));
        }

        // リアクション付与の失敗は同期自体の失敗とは扱わない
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

        Ok((true, result.block_count))
    }
}

#[cfg(test)]
mod tests;
