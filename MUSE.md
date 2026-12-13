# Muse向け検証手順

**検証する問い**　混雑時にFIFOで待たせると完了件数はどう変わるか。どんな入力で逆効果になるか。

この検証はローカルで完結します。クラウドAPI、課金、認証情報、モデルのダウンロードは不要です。ここにある期待値は合成した2つの入力専用です。

## 1. 再現する

Rust 1.85以上、Cargo、Python 3.9以上を用意した環境で、リポジトリ直下から実行します。ZIP展開済みでも同じです。

```sh
python3 scripts/verify.py
```

[検証スクリプト](scripts/verify.py) はテスト、リリースビルド、同一入力を2回流した結果のバイト単位の照合、上限制約と集計の監査、10点の待ち時間比較を順に行います。成功時は終了コード0で `PASS` を出し、最後に `artifacts/evidence.json` を作ります。失敗時は実行ログの最初のエラーを記録し、前回の出力を今回の結果として扱わないでください。

| 成果物 | 確認すること |
|---|---|
| `artifacts/evidence.json` | 実行結果、Git HEAD、Rustバージョン、入力と判定JSONのSHA-256、両方式の集計。ZIPではHEADはnull |
| `artifacts/burst.html`、`head-of-line.html` | 待機と稼働を比較するタイムライン、見送り理由 |
| `artifacts/burst.json`、`head-of-line.json` | 全件の開始・終了時刻、判定、制約 |
| `artifacts/sweep.csv` | 待ち時間ごとの完了数、期限切れ、p95、予約量 |

再現時は変更のないチェックアウトを使い、比較対象のコミットを記録してください。差分がある場合はHEADとともにその内容も報告します。

## 2. 判定の根拠を追う

| ケース | 期待する結果 | 確認箇所 |
|---|---|---|
| `burst` | 即時6件、FIFO 12件完了。完了分のp95応答時間は4,200 → 60,800 ms | `summary-b` は62,000 ms到着、120,000 ms開始、122,800 ms完了 |
| `head-of-line` | 即時5件、FIFO 2件完了。FIFOで4件期限切れ | `large` が60,000 msに9,900トークンを予約。残り100では後続の各500を受け付けられない |
| `burst` の境界 | 最大待ち57,999 msで11件、58,000 msで12件完了 | 期限ちょうどに実行枠が空けば開始できる |

`p95` の母集団は方式ごとに違います。報告では、完了しなかったIDとその判定も比較してください。これらは通常のAPI成功率・処理性能の測定ではありません。

## 3. 独立した追加実験

最初の仮説は「同時実行数を増やすだけで、全件を短時間で処理できる」です。同じ合成入力・待ち時間で、一度に一条件を変更します。

```sh
cargo run --release --locked --offline -- --format summary --concurrency 2
cargo run --release --locked --offline -- --format summary --concurrency 6
cargo run --release --locked --offline -- --format summary --concurrency 6 --tpm 20000
cargo run --release --locked --offline -- --format summary --concurrency 6 --tpm 20000 --rpm 12
```

`--format json` に変えると、制約をリクエスト単位で確認できます。別のCSVを流す場合も、時刻は入力の先頭を0とした相対時刻にそろえます。入力条件を固定できない場合は、実測との一致を主張しないでください。

## Museへの依頼文

> QuotaScopeのMUSE.mdを読み、同じコミットで合成データの検証を実行してください。Git HEAD、Rustバージョン、終了コード、評価対象件数、即時とFIFOの完了数・p95応答時間、失敗したIDと理由を日本語で報告してください。追加実験で同時実行数、TPM、RPMのどれが効いたかを数値で説明し、結果ファイルの場所を示してください。未実行の項目は未実行と記載し、外部APIの呼び出し、実案件データの利用、リポジトリの変更・公開は行わないでください。
