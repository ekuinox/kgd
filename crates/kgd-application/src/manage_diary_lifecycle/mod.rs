//! 日報スレッドのライフサイクル（作成・再開・クローズ・取得）を管理するユースケース。

use std::sync::Arc;

use anyhow::{Context as _, Result};
use chrono::{DateTime, NaiveDate, Utc};
use tokio::sync::Mutex;
use tracing::{info, warn};

use kgd_domain::DiaryEntry;

use super::ports::{Clock, DiaryRepository, DiscordGateway, NotionApi};

mod auto_create;
mod close;
mod types;

pub use types::{
    CloseAndNewOutcome, CloseAndNewPrecheck, DiaryCloseOutcome, DiaryCreateOutcome,
    DiaryLifecycleSettings,
};

/// ボタン有無を確認する際に遡るメッセージ数。
const BUTTON_LOOKBACK_LIMIT: u8 = 10;

/// 日報スレッドのライフサイクルを管理するユースケース。
pub struct ManageDiaryLifecycleUseCase {
    /// 日報リポジトリポート
    repo: Arc<dyn DiaryRepository>,
    /// Notion API ポート
    notion: Arc<dyn NotionApi>,
    /// Discord ゲートウェイポート
    gateway: Arc<dyn DiscordGateway>,
    /// 時刻ポート
    clock: Arc<dyn Clock>,
    /// ライフサイクル設定
    settings: DiaryLifecycleSettings,
    /// 日報スレッド作成の直列化用ロック
    ///
    /// serenity はイベントごとに独立したタスクで処理するため、ボタンの二重押下や
    /// コマンド、投稿をきっかけにした自動作成との同時実行で「存在確認 → 作成」が交錯し、同じ日報日のスレッドが
    /// 二つできることがある。作成処理全体をこのロックで直列化して防ぐ。
    creation_lock: Mutex<()>,
}

impl ManageDiaryLifecycleUseCase {
    /// 新しい ManageDiaryLifecycleUseCase を作成する。
    pub fn new(
        repo: Arc<dyn DiaryRepository>,
        notion: Arc<dyn NotionApi>,
        gateway: Arc<dyn DiscordGateway>,
        clock: Arc<dyn Clock>,
        settings: DiaryLifecycleSettings,
    ) -> Self {
        Self {
            repo,
            notion,
            gateway,
            clock,
            settings,
            creation_lock: Mutex::new(()),
        }
    }

    /// 今日の日報を作成する。既に存在する場合は再開を試みる。
    pub async fn create_or_reopen(&self) -> Result<DiaryCreateOutcome> {
        let _guard = self.creation_lock.lock().await;

        let now = self.clock.now();

        // 既に現在の日報が存在する場合は再開を試みる
        // （早出しで次の日報日を始めていれば、前日ではなくそちらを再開する）
        if let Some(entry) = self.find_current_entry(now).await? {
            let reopened = self.gateway.reopen_thread(entry.thread_id).await?;

            if let Err(error) = self.ensure_close_and_new_button(entry.thread_id).await {
                warn!(
                    error = %error,
                    thread_id = entry.thread_id,
                    "Failed to ensure close button on existing diary thread"
                );
            }

            info!(
                date = %entry.date,
                thread_id = entry.thread_id,
                reopened,
                "Diary thread already exists for the current diary day"
            );

            return Ok(if reopened {
                DiaryCreateOutcome::Reopened {
                    thread_id: entry.thread_id,
                }
            } else {
                DiaryCreateOutcome::ExistsButNotReopened {
                    thread_id: entry.thread_id,
                }
            });
        }

        let (entry, reused_page) = self.create_entry(self.settings.calendar.today(now)).await?;

        Ok(DiaryCreateOutcome::Created {
            thread_id: entry.thread_id,
            page_url: entry.page_url,
            reused_page,
        })
    }

    /// 日報日を指定して日報エントリを取得する。無ければ `None` を返す。
    ///
    /// 古い日報は `date` 列の表現が違うため、[`DiaryCalendar::stored_dates`] の候補を順に引く。
    ///
    /// [`DiaryCalendar::stored_dates`]: kgd_domain::DiaryCalendar::stored_dates
    pub async fn find_by_date(&self, date: NaiveDate) -> Result<Option<DiaryEntry>> {
        for stored in self.settings.calendar.stored_dates(date) {
            if let Some(entry) = self.repo.get_by_date(stored).await? {
                return Ok(Some(entry));
            }
        }
        Ok(None)
    }

    /// 現在の日報エントリを取得する。
    ///
    /// 早出し（一日の始まりより前に次の日報日を開始すること）で作った日報が既にあれば
    /// そちらを返し、無ければ今の日報日のものを返す。どちらも無ければ `None` を返す。
    async fn find_current_entry(&self, now: DateTime<Utc>) -> Result<Option<DiaryEntry>> {
        let calendar = &self.settings.calendar;
        if let Some(next_day) = calendar.early_next_day(now)
            && let Some(entry) = self.repo.get_by_date(next_day).await?
        {
            return Ok(Some(entry));
        }

        self.repo.get_by_date(calendar.today(now)).await
    }

    /// 日報日を指定して Notion ページとスレッドを用意し、日報エントリとして登録する。
    ///
    /// 呼び出し側が `creation_lock` を取り、対象の日報日が未作成であることを確かめてから呼ぶこと。
    ///
    /// # Returns
    /// (登録した日報エントリ, 既存の Notion ページを再利用したかどうか)
    async fn create_entry(&self, date: DateTime<Utc>) -> Result<(DiaryEntry, bool)> {
        let date_str = self.settings.calendar.format(date);
        let (page_id, page_url, reused_page) = self.ensure_page(&date_str).await?;

        let thread_id = self
            .gateway
            .create_diary_forum_post(self.settings.forum_channel_id, &date_str, &page_url)
            .await
            .context("フォーラムスレッドの作成に失敗しました")?;

        let entry = DiaryEntry {
            thread_id,
            page_id,
            page_url,
            date,
            created_at: self.clock.now(),
        };
        // 登録前に失敗すると、次の投稿や押下で同じ日報日のスレッドがもう一つできるため、
        // スレッドを作ったらほかの処理より先に登録する
        self.repo.insert(&entry).await?;

        if let Err(error) = self.ensure_close_and_new_button(thread_id).await {
            warn!(
                error = %error,
                thread_id,
                "Failed to ensure close button on new diary thread"
            );
        }

        info!(date = %date, thread_id, reused = reused_page, "Diary created");

        Ok((entry, reused_page))
    }

    /// 既存の Notion ページを検索し、なければ新規作成する。
    ///
    /// # Returns
    /// (ページ ID, ページ URL, 既存ページを再利用したかどうか)
    async fn ensure_page(&self, date_str: &str) -> Result<(String, String, bool)> {
        if let Some((page_id, page_url)) = self
            .notion
            .find_diary_page_by_title(date_str)
            .await
            .context("Notion ページの検索に失敗しました")?
        {
            info!(page_id = %page_id, "Found existing Notion page");
            return Ok((page_id, page_url, true));
        }

        info!(title = %date_str, "Creating new Notion page");
        let (page_id, page_url) = self
            .notion
            .create_diary_page(date_str)
            .await
            .context("Notion ページの作成に失敗しました")?;
        Ok((page_id, page_url, false))
    }

    /// スレッドにクローズ & 新規作成ボタンがなければ送信する。
    async fn ensure_close_and_new_button(&self, thread_id: u64) -> Result<()> {
        if self
            .gateway
            .has_close_and_new_button(thread_id, BUTTON_LOOKBACK_LIMIT)
            .await?
        {
            return Ok(());
        }

        self.gateway.send_close_and_new_button(thread_id).await?;

        info!(thread_id, "Sent fallback close-and-new button message");

        Ok(())
    }
}

/// 新しい日報スレッドへ案内するメッセージを組み立てる。
fn diary_created_notice(thread_id: u64) -> String {
    format!("新しい日報スレッドを作成しました: <#{}>", thread_id)
}

#[cfg(test)]
mod tests;
