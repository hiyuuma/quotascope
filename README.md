# QuotaScope

**LLMのリクエストを何秒まで待たせると、何件救えるか。** Rust製のCLIとライブラリで、同じリクエスト列を即時送信と先着順の待ち行列（FIFO）に流し、完了件数と待ち時間の変化を比較します。

Offline LLM quota simulator in Rust. Replay a trace against token, request and concurrency limits. Compare immediate admission with a deadline-limited FIFO queue. No API keys or external crates.

[再現手順 / Muse](MUSE.md) · [設計と計算量](docs/design.md) · [入力サンプル](examples/burst.csv) · [照合テスト](tests/oracle.rs)

![12件の合成負荷で即時送信は6件、FIFOは12件完了。完了分のp95応答時間は4.2秒から60.8秒に延びる](docs/preview.png)

## まず試す

Rust 1.85以降とCargoを使用します。ビルド後のバイナリは単体で動作します。

```sh
git clone https://github.com/hiyuuma/quotascope.git
cd quotascope
cargo run --offline --locked --release
cargo run --offline --locked --release -- --format html > report.html
```

`report.html` をブラウザで開くと、リクエストごとの待機区間・実行区間・見送り理由を確認できます。ネットワーク接続もJavaScriptも不要です。

## 2つのケースから分かること

共通条件は10,000 TPM、6 RPM、同時実行2件。各時間は**完了したリクエスト**の到着から完了までのp95です。すべて架空の入力です。

| 入力 | 即時送信 | FIFO・最大60秒待ち | 読み取り |
|---|---:|---:|---|
| [短時間の集中](examples/burst.csv) | 6/12件・4.2秒 | 12/12件・60.8秒 | 完了件数は倍増。会話用途なら待ち時間が問題になり得る |
| [先頭で大きな依頼が待つ](examples/head-of-line.csv) | 5/6件・0.1秒 | 2/6件・60.0秒 | 後続の小さな4件が期限切れになる |

1つ目のケースで、最大待ち時間を5秒にすると **8件完了・p95は6.5秒** です。15秒と30秒ならどちらも9件完了ですが、p95は17.5秒と31.5秒に分かれます。比較する際はどのリクエストが完了したかも確認してください。

```sh
# 同じ入力で待ち時間だけを変える
cargo run --release --locked --offline -- examples/burst.csv --max-wait-ms 5000
# 先頭の大きな予約が後続を止める様子を見る
cargo run --release --locked --offline -- examples/head-of-line.csv --format html > queue.html
# 標準入力で受け取り、全件の判定をJSONで保存する
cargo run --release --locked --offline -- - --format json < examples/burst.csv > decisions.json
```

## 手元の条件に合わせる

| オプション | 初期値 | 意味 |
|---|---:|---|
| `--tpm` | 10000 | 直近60秒に開始したリクエストの予約トークン合計の上限 |
| `--rpm` | 6 | 同じ60秒間に開始できる件数 |
| `--concurrency` | 2 | 処理中の件数の上限 |
| `--max-wait-ms` | 60000 | FIFOで到着から開始まで待てる時間。0も可 |
| `--format` | `text` | `text`、`html`、全件の`json`、集計のみの`summary`（JSON） |

入力ファイルを省略すると内蔵の12件を使用します。`-` を渡すと標準入力を読みます。

```csv
id,arrival_ms,tokens,duration_ms
job-001,0,3200,4200
job-002,200,2800,3000
job-003,450,1800,2400
```

- `id` は一意な匿名ID。半角英数字と `_ . : -` を1〜64文字使用します。
- `arrival_ms` は起点からの経過ミリ秒です。昇順で同時刻なら行順に判定します。
- `tokens` は開始時に消費すると仮定する予約量、`duration_ms` は開始後の処理時間。どちらも正整数です。
- ヘッダー固定、UTF-8、カンマ区切り。引用符、空行、余分な列は受け付けません。最大32 MiB、25万件です。
- 実データを使う場合は、ローカル専用の `local/` に匿名化した4列だけを置きます。プロンプト本文、顧客名、認証情報は不要です。

## 再現と検証

```sh
cargo test --offline --locked
python3 scripts/verify.py
```

2行目だけでもテスト・リリースビルド・2シナリオ・10通りの待ち時間の比較を実行できます。Python 3.9以降の標準ライブラリを使って、Rustが出力したJSONから上限違反や集計値を独立にチェックします。結果は `artifacts/` に保存されます。

判定エンジンは仮想時刻を次の制約解除イベントまで進めます。`VecDeque` で予約の失効順、`BinaryHeap` で処理終了順を別々に管理し、長い待ち時間でも1ミリ秒ずつ走査する必要がありません。独立した全履歴モデルと256系列、計24,576判定を照合します。

## 適用範囲

単一の共有枠、開始時の一括予約、直近60秒の移動窓を仮定します。実際のプロバイダー固有の算定式、短いバースト制御、再試行、ネットワーク障害、処理時間の負荷依存性は含みません。`throttled` はモデル上の受付見送りを指します。実環境のHTTP 429発生数を示す値とは区別してください。
