# アーキテクチャ

kgd はクリーンアーキテクチャに沿って、ワークスペースを層ごとの crate に分割している。
依存方向は常に外側から内側のみで、Cargo の依存関係によりコンパイル時に強制される。

設計判断の経緯は [ADR](adr/) に記録している。

## 層構成と依存方向

```mermaid
graph TD
    subgraph outer["外側 (フレームワーク・IO)"]
        BIN["kgd (binary)<br>main / config / version /<br>bootstrap (Composition Root)"]
        PRES["kgd-presentation<br>Controller (DiscordController / owntracks_router / viewer_router) / Presenter"]
        INFRA["kgd-infrastructure<br>ポートの実装 (アダプタ)<br>serenity / sqlx / reqwest / notion-client"]
    end
    APP["kgd-application<br>ユースケース / ポート (trait) / 入出力 DTO"]
    DOM["kgd-domain<br>エンティティ / 純粋ロジック<br>(IO ライブラリ依存ゼロ)"]

    BIN --> PRES
    BIN --> INFRA
    BIN --> APP
    BIN --> DOM
    PRES --> APP
    PRES --> INFRA
    PRES --> DOM
    INFRA --> APP
    INFRA --> DOM
    APP --> DOM
```

補足: kgd-presentation から kgd-infrastructure への依存は、serenity という同一フレームワークの
アダプタ (`to_sync_message` など) を共有するためのもの。依存方向の規則
（内側の層は外側を知らない）には違反しない。

## 各層の責務

| crate | 置くもの | 置かないもの |
|---|---|---|
| kgd-domain | エンティティ (DiaryEntry, SyncMessage など)、純粋関数 (URL 解析、OGP 解析、毎時同期の判定、転記本文の組み立て) | IO ライブラリへの依存すべて (serenity / sqlx / reqwest / tokio) |
| kgd-application | ユースケース (Interactor)、ポート (trait)、設定 DTO、ScheduledJob | ポートの実装、serenity / sqlx / reqwest への依存 |
| kgd-infrastructure | ポートの実装 (アダプタ)、マイグレーション、Scheduler ランナー | ビジネスロジック・判断ロジック |
| kgd-presentation | Discord イベントを受ける Controller (DiscordController)、OwnTracks の HTTP 受け口 (owntracks_router)、位置ログのビューア (viewer_router、埋め込んだ画面の配信)、結果を文言・embed・API の応答に変換する Presenter | ビジネスロジック (ユースケース呼び出しに徹する) |
| kgd (binary) | 設定の読み込み、各層の組み立てと配線 (bootstrap) | 上記以外のロジック |

新しいコードを足すときの判断基準:

- 外部サービスや OS への入出力 → ポートを kgd-application に定義し、実装を kgd-infrastructure に置く
- 判断・変換のロジック → 可能な限り kgd-domain の純粋関数として書き、単体テストを付ける
- ユーザーへ見せる文言 → kgd-presentation の Presenter (純粋関数としてテスト可能に)
- ただし application のジョブと presentation の両方が使う文言 (位置ログのレポートの `format_location_report` など) は、両者が依存できる kgd-domain の純粋関数に置く

## ポートと実装の対応

| ポート (kgd-application) | 実装 (kgd-infrastructure) | テスト用モック |
|---|---|---|
| NotionApi | NotionClient | MockNotionApi |
| DiaryRepository | DiaryStore (sqlx / PostgreSQL) | MockDiaryRepository |
| DiscordGateway | SerenityGateway | MockDiscordGateway |
| OgpClient | OgpFetcher | MockOgpClient |
| AttachmentDownloader | ReqwestDownloader | MockAttachmentDownloader |
| ImageConverter | HeifConverter (libheif) | MockImageConverter |
| Clock | SystemClock | MockClock |
| WolSender | UdpWolSender | MockWolSender |
| ServerProber | SurgeProber (ICMP ping) | MockServerProber |
| LocationRepository | LocationStore (sqlx / PostgreSQL) | MockLocationRepository |
| DiaryPostRepository | DiaryPostStore (sqlx / PostgreSQL) | MockDiaryPostRepository |
| MapRenderer | TileMapRenderer (reqwest + tiny-skia, OSM タイル) | MockMapRenderer |

モックは `#[cfg_attr(test, mockall::automock)]` による自動生成。
ユースケースの単体テストは `cargo test -p kgd-application` で、serenity / sqlx / libheif を
ビルドせずに実行できる。

## ユースケース一覧

| ユースケース | 役割 |
|---|---|
| SyncDiaryMessageUseCase | メッセージを Notion ページへ同期 (添付アップロード、URL 変換、OGP 取得) |
| RelayWriteChannelMessageUseCase | 書き込み用チャンネルの投稿を今日の日報スレッドへ転記し、編集・削除に追従 (今日の日報が無ければ作成を依頼する) |
| ManageDiaryLifecycleUseCase | 日報スレッドの作成・再開・クローズ、クローズ & 新規作成、投稿をきっかけにした自動作成、日報日からの日報の取得 |
| RunDiaryMaintenanceUseCase | 毎時の未同期メッセージ走査 |
| WakeServerUseCase | Wake-on-LAN パケットの送信 |
| CheckServerStatusUseCase | サーバー死活確認 |
| RecordLocationUseCase | OwnTracks から受信したメッセージを解釈して保存する |
| BuildLocationReportUseCase | 日報日の位置ログから地図画像と集計値を作る (届け先は知らない) |
| PublishDiaryPostUseCase | bot が作った内容を日報日のスレッドと Notion ページへ載せ、段ごとに完了を記録する |
| BrowseLocationHistoryUseCase | 暦日で選んだ期間の位置ログを、日ごとの集計と地図用の軌跡 (上限を超えたら間引く) にまとめる |

## 代表的な処理フロー

### メッセージ同期 (日報スレッドへの投稿)

```mermaid
sequenceDiagram
    participant D as Discord
    participant H as DiscordController<br>(presentation)
    participant S as SyncDiaryMessageUseCase<br>(application)
    participant N as NotionApi
    participant R as DiaryRepository

    D->>H: message イベント
    H->>H: serenity Message → SyncMessage 変換
    H->>R: get_by_thread (日報スレッドか確認)
    H->>S: sync(page_id, message)
    S->>S: URL 解析・ブロック構築 (domain 純粋関数)
    S->>N: upload_file (添付があれば)
    S->>N: append_blocks
    S->>R: insert_message_block (対応を記録)
    H->>D: 同期済みリアクション付与
```

### 日報スレッドの作成 (重複防止)

同じくイベントが並行実行されるため、クローズ & 新規作成ボタンの二重押下や `/diary new`、
投稿をきっかけにした自動作成との同時実行で「存在確認 → 作成」が交錯しうる。`ManageDiaryLifecycleUseCase` は作成処理全体を
プロセス内のロックで直列化し、ロックを取った直後に対象の日報日を再確認することで、
同じ日報日のスレッドが二つ作られるのを防ぐ ([ADR-0016](adr/0016-serialize-diary-thread-creation.md))。

### 書き込み用チャンネルからの転記 (順序保証)

Discord のイベントハンドラはイベントごとに並行実行されるため、転記処理はキューを介して
単一ワーカーが直列に処理する。これによりスレッドへの転記順と Notion のブロック順が
投稿順に揃う ([ADR-0005](adr/0005-serialize-write-channel-relay.md))。

今日の日報が無ければ、最初の投稿をきっかけに作成してから転記する
([ADR-0017](adr/0017-create-diary-on-first-post.md))。

```mermaid
sequenceDiagram
    participant D as Discord
    participant H as DiscordController
    participant Q as mpsc キュー
    participant W as run_relay_worker<br>(単一タスク)
    participant RL as RelayWriteChannelMessageUseCase

    D->>H: message イベント (並行)
    H->>Q: WriteChannelEvent::Posted を送信 (即返る)
    Note over Q,W: 到着順に 1 件ずつ処理
    W->>Q: recv
    W->>RL: relay(message)
    RL->>RL: 今日の日報を取得 (無ければ作成)
    RL->>RL: Notion 同期 → スレッドへ転記 → 対応記録
```

### 定時処理

```mermaid
sequenceDiagram
    participant SC as Scheduler<br>(infrastructure)
    participant J as ScheduledJob<br>(HourlySyncJob / DailyLocationReportJob)
    participant M as RunDiaryMaintenanceUseCase

    loop 60 秒ごと
        SC->>J: tick()
        J->>M: check_hourly_sync
        M->>M: 実行すべきかを判定 (domain 純粋関数 + Clock)
        Note over M: 時刻条件を満たすときだけ IO を実行
    end
```

ジョブの追加は ScheduledJob trait の実装と bootstrap での register のみ
([ADR-0004](adr/0004-minimal-scheduler-with-job-self-decision.md))。

## 位置ログのビューア (web/)

ブラウザで位置ログを見る画面は、リポジトリ直下の `web/` にある React、Vite、TypeScript のアプリである。
Docker のビルドの段でビルドし、kgd-presentation が rust-embed で `web/dist` をバイナリに埋め込んで `/viewer/` 以下で配信する ([ADR-0014](adr/0014-build-viewer-with-react-and-embed-it.md))。

API の入出力の型は kgd-presentation の DTO を正とする。
DTO から schemars で `web/src/api/schema.json` を書き出し、自前の変換スクリプトで `web/src/api/schema.gen.ts` (valibot のスキーマ) を作る。
画面は応答を必ずこのスキーマで検証してから使う。
型を変えたら `just gen-api` で両方を作り直す。
生成し忘れは、Rust のテストと CI の web ジョブがそれぞれ検出する。

`web/dist` が無くても kgd はビルドでき、そのときは未ビルドの案内を返す。
`web/dist` の中身が変わると kgd-presentation の `build.rs` がクレートを作り直させるため、`just web-build` のあとに kgd をビルドし直せば新しい画面が埋め込まれる。

画面は「今日」やよく使う範囲を、ブラウザの現地ではなくサーバーの暦で決める。
起動時に `GET /viewer/api/calendar` で日を区切るタイムゾーンを受け取り、開いたまま 0 時を過ぎたら追いかける。

ビューアは OwnTracks の受け口と同じ待ち受けに置き、ログインの代わりに Cloudflare 経由の印、送信元の許可リスト、`Host` の許可リスト (DNS rebinding の対策) で守る ([ADR-0013](adr/0013-guard-viewer-sharing-the-owntracks-listener.md))。

```mermaid
sequenceDiagram
    participant B as ブラウザ (LAN)
    participant G as guard (presentation)
    participant A as handle_history (presentation)
    participant U as BrowseLocationHistoryUseCase
    participant R as LocationRepository

    B->>G: GET /viewer/api/history?from&to
    G->>G: Cloudflare の印 / 送信元の許可リスト / Host の許可リスト
    G->>A: 通す
    A->>U: browse(from, to)
    U->>U: 期間を検証 (逆向き、10 年超、年の範囲外は 400)
    U->>R: locations_between (1 回)
    U->>U: 暦日ごとに集計、軌跡を間引く (domain 純粋関数、spawn_blocking)
    A->>B: JSON (Presenter が DTO に変換)
```

集計と間引きは CPU を長く使うため、`spawn_blocking` で非同期のワーカーの外に出し、OwnTracks の受け口や Discord の処理を止めないようにする。
長い期間はメモリも多く使うため、同時にまとめる期間は 1 つに絞る。

## テスト戦略

- 判断・変換ロジックは kgd-domain の純粋関数とし、時刻や IO の結果は引数で受ける
- ユースケースはポートのモック (mockall) で、呼び出し順序・回数・引数を検証する
- Presenter の文言・embed 組み立ては純粋関数としてテストする
- アダプタ (infrastructure) は薄く保つ。判断ロジックを持たないものは単体テストの対象にしない
- ただし NotionClient のように再試行などの判断を持つアダプタは、ベース URL を差し替えて
  スタブ HTTP サーバーへ向け、実際の通信でリクエストの組み立てと再試行を検証する
- 単体テストは各モジュールの `mod tests` (ディレクトリモジュールの tests.rs / tests/) に置く
