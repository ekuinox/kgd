# Architecture Decision Records

設計上の重要な決定とその理由を記録する。1 決定 = 1 ファイル。

書式: 各 ADR は「ステータス / 文脈 / 決定 / 結果」の 4 節で構成する。
一度受理した ADR は書き換えず、覆す場合は新しい ADR で上書きして相互にリンクする。

| # | タイトル | ステータス |
|---|---|---|
| [0001](0001-adopt-clean-architecture.md) | クリーンアーキテクチャの採用と層ごとの crate 分割 | 受理 |
| [0002](0002-ports-with-dynamic-dispatch.md) | ポートは trait + 動的ディスパッチ (Arc dyn) で抽象化する | 受理 |
| [0003](0003-domain-dto-at-serenity-boundary.md) | serenity の型は境界でドメイン DTO に変換する | 受理 |
| [0004](0004-minimal-scheduler-with-job-self-decision.md) | スケジューラは最小の固定間隔ランナー + ジョブ内自己判定 | 受理 |
| [0005](0005-serialize-write-channel-relay.md) | 書き込みチャンネルの転記は単一ワーカーで直列化する | 受理 |
| [0006](0006-retry-notion-requests-and-surface-failures.md) | Notion 通信は副作用の有無で再試行範囲を分け、失敗はユーザーへ見せる | 受理 |
| [0007](0007-diary-day-starts-at-day-start-hour.md) | 日報の一日は day_start_hour から始まる | 受理 (結果の一部を 0008、自動クローズ通知を 0017 が更新) |
| [0008](0008-start-next-diary-day-before-day-start-hour.md) | 一日の始まりより前でも次の日報を開始できるようにする | 受理 (結果の一部を 0017 が更新) |
| [0009](0009-render-maps-with-tiny-skia.md) | 地図描画に staticmap を採用せず tiny-skia を直接使う | 受理 |
| [0010](0010-do-not-impute-missing-motion.md) | 移動種別の欠損を補完しない | 受理 |
| [0011](0011-publish-bot-posts-to-diary.md) | bot が作った内容は PublishDiaryPostUseCase を通して日報へ載せる | 受理 (決定の一部を 0012 が更新) |
| [0012](0012-leave-closed-diary-threads-untouched.md) | クローズ済みの日報スレッドには触れず Notion だけに載せる | 受理 |
| [0013](0013-guard-viewer-sharing-the-owntracks-listener.md) | ビューアを OwnTracks の受け口と同じ待ち受けに置き、多重のガードで守る | 受理 (結果の一部を 0015 が更新) |
| [0014](0014-build-viewer-with-react-and-embed-it.md) | ビューアの画面は React と Vite で作り、バイナリに埋め込み、API の型は Rust から生成する | 受理 |
| [0015](0015-publish-viewer-through-aoi-gateway.md) | ビューアを aoi-gateway 経由でも公開し、Access と cloudflared の検証に任せる | 受理 |
| [0016](0016-serialize-diary-thread-creation.md) | 日報スレッドの作成はロックで直列化し、作成直前に再確認する | 受理 (結果の一部を 0017 が更新) |
| [0017](0017-create-diary-on-first-post.md) | 日報は書き込み用チャンネルへの最初の投稿で自動作成する | 受理 |
