//! 投稿をきっかけにした日報の自動作成処理。

use anyhow::Result;
use tracing::{info, warn};

use kgd_domain::DiaryEntry;

use super::{ManageDiaryLifecycleUseCase, diary_created_notice};

impl ManageDiaryLifecycleUseCase {
    /// 現在の日報エントリを返す。無ければ今の日報日の日報を作り、前の日報をクローズする。
    ///
    /// 早出しの起点にはしない。一日の始まりより前に呼ばれても、作るのは今の日報日の日報である。
    pub async fn ensure_current_entry(&self) -> Result<DiaryEntry> {
        // ほとんどの投稿では日報が既にあるため、まずロックを取らずに確かめる
        if let Some(entry) = self.find_current_entry(self.clock.now()).await? {
            return Ok(entry);
        }

        let _guard = self.creation_lock.lock().await;

        // ロックを待つ間にボタンやコマンドで作られていることがあるため、ここで再確認する
        let now = self.clock.now();
        if let Some(entry) = self.find_current_entry(now).await? {
            return Ok(entry);
        }

        let today = self.settings.calendar.today(now);
        let previous = self
            .repo
            .get_latest_entry()
            .await?
            .filter(|entry| entry.date < today);

        let (entry, _) = self.create_entry(today).await?;
        info!(
            thread_id = entry.thread_id,
            "Diary created automatically for a write channel message"
        );

        // 日報は作れているので、以降の失敗で投稿の転記まで止めない
        if let Err(error) = self
            .gateway
            .send_text(
                self.settings.write_channel_id,
                &diary_created_notice(entry.thread_id),
            )
            .await
        {
            warn!(error = %error, "Failed to announce automatically created diary thread");
        }
        if let Some(previous) = previous {
            self.close_previous_thread(previous.thread_id).await;
        }

        Ok(entry)
    }

    /// 前の日報スレッドをクローズする。既にクローズ済みか見つからなければ何もしない。
    async fn close_previous_thread(&self, thread_id: u64) {
        let result = match self.gateway.thread_state(thread_id).await {
            Ok(Some(state)) if !state.is_closed() => self.gateway.close_thread(thread_id).await,
            Ok(_) => return,
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => info!(thread_id, "Previous diary thread closed automatically"),
            Err(error) => {
                warn!(error = %error, thread_id, "Failed to close previous diary thread");
            }
        }
    }
}
