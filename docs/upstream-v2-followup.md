# NDLOCR-Lite 2.0.0 の追加評価

基準は PR #30 の `e443eb6`。公式モデルと正解のバイト列を固定し、前回の10ページおよび追加対照で差分を測る。採点は `tools/eval_ocr_metrics.py` の strict CER。印刷物では純 v2 と混合モデル（v1 DEIM + v2 PARSeq）を比較し、入力ごとの文字誤りも確認する。

## Phase 1　強く圧縮される横書きの再判定

PARSeq 50 に分類された横書きのうち、その入力縦横比の2倍以上に広い crop、24字以上の認識結果、平均信頼度0.95以上0.996以下の行を対象にする。同じ crop をロード済み PARSeq 100 で再読する。信頼度0.99以上で0.004以上改善し、空白を除いた文字列の共通先頭・末尾を除く変更区間が新旧とも3字以下の候補を採用する。変更が行全体に及ぶ場合や再読エラーでは元に戻す。カスケード無効時は対象外。

## Phase 2　縦中横

upstream の行・列投影に基づき、縦列内の横に並んだ数字・英字候補を検出する。前後の縦書きを縦方向で、候補だけ横方向で PARSeq に渡す。元の結果の前後が再読と完全一致し、横書き候補が高信頼の半角英数字2〜4字で、空白を除く実文字列が変わる場合だけ採用する。1列に候補が複数ある場合、前後を確認できない場合、空結果や推論失敗は元の結果を保持する。まず明示指定のページ OCR で評価する。行の順序や矩形は認識結果に合わせて変更しない。

縦中横の再認識対象は、他の選択済み領域と大きく重ならない縦列に限る。数字が独立検出されたうえで縦列にも含まれる場合は、再認識による二重出力を防ぐ。

## Phase 3　出力時の異体字包摂

公式2.0.0のマッピングを固定して利用する。単文字と2文字の対応を区別し、公式実装と同じく2文字の一致を先に置換してから単文字表を各文字に一度適用する。`recognize` と `recognize-page` の `--character-inclusion` またはページ API の対応オプションで明示的に有効化する。ページ API では最終行に適用し、TXT・DOCX・trace の最終本文を揃える。認識過程と行順は包摂前の情報を使う。CER 改善への計上は行わない。

ブラウザーの `createRecognizer` でも `enableTcy` と `characterInclusion` をそれぞれ独立して指定できる。両方の既定は無効。

公式の [マッピング CSV](https://github.com/ndl-lab/ndlocr-lite/blob/1f3adc7af311af1ce4cbbd4d9089f30781d01313/src/config/character_inclusion_mapping.csv)（国立国会図書館、CC BY 4.0、SHA-256 `8407ad1b322fda88a56f872721feaae397f23520eb5c9894fac96caba5b532bc`）から source と target の列だけを TSV に変換した。元データは [次世代デジタルライブラリーの jd_book](https://github.com/ndl-lab/tugidigi-web/blob/master/src/main/resources/config/index/jd_book.json)。4,905件すべてについて、キー、置換先、キーを連結した入力で公式 Python との出力一致を検証した。固有名詞にも表が適用され、官報の実出力では「大阪」が「大坂」に変わったため、原文の表記を保持する用途では既定のまま利用する。

## 印刷物の再判定結果

前回と同じ10ページ、8,602文字を採点した。縦中横と異体字包摂は無効。基準の PR #30 と同じモデルを使った。

| モデル構成 | 前回誤り | 今回誤り | 今回 CER | 今回の相対削減 |
| --- | ---: | ---: | ---: | ---: |
| v1 | 242 | 239 | 2.778% | 1.24% |
| v2 一式 | 236 | 231 | 2.685% | 2.12% |
| v1 DEIM ＋ v2 PARSeq | 231 | 225 | 2.616% | 2.60% |

入力ごとの strict CER 悪化は3構成とも0件。同梱印刷物5枚では v2 一式が104→99誤り、混合が99→93誤り。v2 一式の `ndl_accessibility_p2` は17→13、混合は17→11。v2 一式の `jma_kobe_notice` は58→57。旧実装・旧モデルの297誤りを基準とすると、今回の混合構成で24.24%削減した。

追加対照は既存の長行・短文6枚と、既存印刷ページを縮小・JPEG変換した4枚。4,171文字で v1 が199→194、v2 一式が239→234、混合が201→193誤り。入力ごとの悪化は3構成とも0件。変換版は元と同じ資料なので独立した実資料の評価には数えない。

## 縦中横の結果

固定した合成24ページを公式 v2 モデルで前後比較した。通常の縦書き6枚は本文までバイト一致。縦中横18枚では、180文字に対して53→42誤り（20.75%削減）、strict CER は29.444%→23.333%。9枚が改善し悪化は0枚。数字に加えて `AB` と `CD` の復元を確認した。4桁が独立行と縦列に重複検出される例は残る。一般の紙面での精度は今回の合成比較から推定しない。

## 再実行

印刷物は [前回の再実行手順](upstream-v2.md#再実行) の `BASE` を `e443eb6`、`NEW` を本変更の CLI に替え、同じモデル構成同士を比較する。追加対照は `tests/fixtures/long_line_split` の `observations_gothic24`、`japanese_mincho36`、`library_gothic36`、`uri_mincho24`、`control_ja_gothic36`、`control_en_mincho24` と、`docs/benchmarks/deim-edge/quality` の `ndl_accessibility_p2_half`、`ndl_accessibility_p2_jpeg75`、`jma_kobe_notice_jpeg90`、`jma_climate_2025_half`。

縦中横の前後比較は v2 アセットを取得したうえで、同じ CLI のオプションを切り替える。

```bash
python3 tools/fetch_upstream_assets.py models --version v2
cargo build --release --features onnx
BIN=target/release/ndlocr-lite-rs
FIXTURES=tests/fixtures/tate_chu_yoko
OUT=tmp/eval/tate-chu-yoko
mkdir -p "$OUT"/{off,on}
export NDLOCR_INTRA_THREADS=1 NDLOCR_PARSEQ_PARALLELISM=1 RAYON_NUM_THREADS=1
for image in "$FIXTURES/images/"*.png; do
  name="${image##*/}"
  name="${name%.png}"
  "$BIN" recognize-page --model-set v2 --image "$image" --output-txt "$OUT/off/$name.txt"
  "$BIN" recognize-page --model-set v2 --enable-tcy --image "$image" --output-txt "$OUT/on/$name.txt"
done
python3 tools/eval_ocr_metrics.py --truth-dir "$FIXTURES/truth" --normalize strict --require-all \
  --system "off=$OUT/off" --system "on=$OUT/on" --baseline-system off
```
