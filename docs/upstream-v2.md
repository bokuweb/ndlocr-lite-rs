# NDLOCR-Lite 2.0.0 取り込み仕様と精度評価

初回評価以降のモデル再判定、縦中横、異体字包摂は [追加評価](upstream-v2-followup.md) を参照。

## Phase 1　公式モデルの取得と CLI

2026-11-24 公開の [2.0.0](https://github.com/ndl-lab/ndlocr-lite/releases/tag/2.0.0)（`1f3adc7`）を固定する。公式公開先の DEIM、PARSeq 30・50・100 と、固定タグの文字集合・ライセンス通知を既存のハッシュ検証付き取得手順で扱う。旧版の取得・再検証も継続できるようにする。

`--model-set v2` を `detect`、`recognize`、`recognize-page` に追加する。未指定のモデルと文字集合を取得スクリプトの出力名から解決し、明示的なモデル・文字集合の指定を優先する。ライブラリには引き続き明示的なパスを渡せる。単行推論は従来どおり PARSeq 100 を使用する。

## Phase 2　評価と採否

基準は Rust `5f99251` と 1.3.1 と同一の固定済み資産。実 CLI の設定を固定して、DEIM 単独、PARSeq 30・50 単独、両方の置換を比較する。100 と文字集合は両版で同じ SHA-256。比較対象は同梱評価5枚、縦書き・横書きの公式手書きサンプル各1枚、既存の官報2段2枚、官報の既存全ページ1枚。正解は既存の転記を使用し、公式横書き手書きのみ画像から実行前に転記した。補助比較の入力は個別に報告する。実行前に画像と正解を固定し、変更ごとに同一入力を使う。

`tools/eval_ocr_metrics.py` の strict CER を主指標にし、basic と未正規化を併記する。文字誤り削減率は (旧 edit 数 − 新 edit 数) / 旧 edit 数。素材別の悪化と、検出エラーやフォールバックを trace で確認する。タイル検出やカスケード設定を試す際は同条件で旧版も測る。設定変更が入力ごとの回帰を引き起こす場合は従来の既定を維持し、利用者が v2 を選択できるようにする。

upstream の重複領域除去、読順、句読点空白、縦中横を Rust の既存処理と照合し、差と効果を確認する。DAISY、表 HTML、異体字包摂、GUI は OCR 本文の精度とは別機能として差分一覧に記録する。

### ページ API とブラウザー

フォークのページ API とブラウザーにも同じモデルセットを追加する。`PageOptions::for_model_set` と `createRecognizer({modelSet: "v2", ...})` は、CLI と同じ資産を選択する。既存の引数省略時は v1 と等価。ブラウザーで v2 は取得したファイルを指定のベース URL から配信する。

### 縦書きページの行検出

同梱の手書き画像では旧・新 DEIM とも縦6列を検出する。一方、横段の画素投影も同じ画像で複数段を返し、認識前に縦列を横書き行で置換していた。画像内の信頼度0.5以上の行候補に、幅の3倍以上の高さを持つ互いに重ならない縦列が3本以上あり、同等の信頼度・縦横比で横書き行の支持がないとき、横段への置換より DEIM を優先する。DEIM がない場合、重複検出だけの場合、横書き行の支持がある場合は従来の選択を使う。この判定は v1 と v2 の両方に適用する。

実モデル回帰では CLI と Chromium の v2 プリセットが指定のモデルを読み、手書き縦書きを縦6列として出力することを確認する。

### 薄い地色を持つ横書きの重複検出

横書き手書きの v2 検出では、二つの強い行を覆う弱い結合領域が検出される。既存の二行による抑制は白 RGB 255、255、255 以外の画素をすべて独立したインクとみなすため、薄い地色だけで除外に失敗する。支持行の外側が純白、または4分の3以上が淡い地色であるときだけ除外する。通常の行投影と同じ平均 RGB 220 未満の画素が支持行から離れた場所にあれば候補を保持し、純白が主体の余白でも孤立した淡い印を保持する。二行を含む既存の矩形・信頼度条件を適用する。

### 極端に横長の ASCII 行

新 DEIM が中サイズに分類した横長行で、PARSeq 50 が高信頼の短い途中結果を出す例を確認した。元 crop が中サイズ入力の縦横比の1.5倍以上で、初回が24字以下の印字可能 ASCII、英数字が12字以上ある場合に限り、同じ crop を既存の PARSeq 100 で再確認する。再認識の平均信頼度が0.95以上で、既存文字を順序・大文字小文字・句読点ごと保存したまま、途中に ASCII 句読点を補い、英数字を8字以上続けた場合だけ採用する。優先順の変更や特定の URL への置換は行わない。

### 同じ行の先頭・末尾の二重出力

v2 が一つの行と、その先頭に重なる短い領域を異なる行クラスで検出する例を確認した。両方の認識信頼度が0.95以上で親の信頼度が子以上、親が子の3倍以上の長さ、子の短軸が親の短軸の80%以上かつ両辺が親に収まり、長軸の端が子の短軸長の1/4以内で一致した場合を対象にする。子の本文が3文字以上で、同じ端の親本文と完全一致する子だけを出力から除く。認識文字の補正や追加推論は行わない。

### 横書き短モデルの途中停止

別の横書き手書きでは、PARSeq 30 が高信頼の仮名5字で停止し、50・100 は同じ先頭を維持して残りを認識した。30 入力の縦横比の4分の3以上の横長 crop、信頼度0.95以上の仮名4〜6字、他の行と大きく重ならない行だけを対象とする。50・100 が同じ先頭と同じ長さを出し、どちらも信頼度0.95以上、仮名だけの後続が8〜20字かつ位置ごとの一致が75%以上の場合に限り、信頼度が高い方を選ぶ。二つの結果を混ぜて新しい文字列は作らない。

## upstream 差分の採否

| 変更 | 確認内容 |
| --- | --- |
| DEIM と PARSeq | 公式 v2 を追加。PARSeq 100、文字集合、ライセンス通知は SHA-256 が v1 と一致。配布 DEIM の4つの出力は既存の Rust とブラウザーの推論で読める。 |
| DEIM の同クラス重複抑制 | upstream は小さい領域の90%以上が重なると大きい方を優先する。横書き手書きの v2 trace にその条件を適用すると、低信頼の結合領域が本来の強い `line_main` 2件を抑える。Rust では二行の画素支持と認識結果を使った抑制を採用。 |
| 読み順 | リリースノートにある [upstream #65](https://github.com/ndl-lab/ndlocr-lite/pull/65) は XY cut の縦横分岐の修正。配布タグ `2.0.0` の該当ファイルは `1.3.1` と同じで、Rust は既に実際の向きで縦横を分岐する。縦列を横段で上書きする Rust 側の問題を修正。 |
| 和文句読点前後の ASCII 空白 | 対象ページの前後結果に適用したところ、本文の変化は0件。画素で空白を判定する既存処理を維持。 |
| 縦中横 | 公式 `tcy_wrapper.py` は `1.3.1` と同じで、固定タグの CLI では `--enable-tcy` が必要。縦中横の個別スコアは今回の本文評価に含まない。 |
| DAISY、異体字包摂、表 HTML、Markdown スタイル、GUI、Python 配布 | 出力形式・アプリ機能として確認。今回の Rust OCR 本文比較とモデルの取り込み範囲から外した。 |

## 評価結果

macOS arm64、CPU、ONNX Runtime 1.25.0。画像と正解を固定し、全10枚の実 CLI を比較した。以下は `strict` の文字誤り数と、正解8,602文字に対する CER。相対削減率は旧 Rust と v1 モデルの297誤りを基準にした。

| モデル構成 | 旧パイプライン | 修正後 | 修正後 CER | 相対削減率 |
| --- | ---: | ---: | ---: | ---: |
| v1 | 297 | 242 | 2.813% | 18.52% |
| v2 DEIM ＋ v1 PARSeq | 335 | 264 | 3.069% | 11.11% |
| v1 DEIM ＋ v2 PARSeq | 313 | 231 | 2.685% | 22.22% |
| v2 | 369 | 236 | 2.744% | 20.54% |

v2 モデルを固定して実装だけを替えた場合も369→236誤りで36.04%削減した。未正規化 CER は旧 v1 の8.410%（771/9,168）から修正後 v2 の7.701%（706/9,168）へ、`basic` CER は8.311%（761/9,157）から7.590%（695/9,157）へ改善した。

| 入力 | 正解文字数 | 旧 v1 | 修正後 v1 | 修正後 v2 |
| --- | ---: | ---: | ---: | ---: |
| 縦書き手書き | 83 | 73 | 18 | 5 |
| 横書き手書き | 68 | 7 | 7 | 6 |
| 官報 confirmation 2段 | 1,587 | 33 | 33 | 33 |
| 官報 final-holdout 2段 | 1,148 | 32 | 32 | 31 |
| 官報 heldout 全ページ | 2,784 | 57 | 57 | 57 |
| jma_climate_2025 | 749 | 21 | 21 | 21 |
| jma_kobe_notice | 986 | 56 | 56 | 58 |
| ndl_accessibility_p2 | 965 | 10 | 10 | 17 |
| ndl_logo_ja | 7 | 0 | 0 | 0 |
| scaned0 | 225 | 8 | 8 | 8 |

手書き2枚は80→11誤り（86.25%削減）。同梱印刷物5枚は95→104誤り、官報3枚は122→121誤り。固定した補助5枚（`chromatic_panels/header.png`、`font_emulation_context/page.png`、`paper_shading/page.png`、`stacked_vertical/body.png`、`vertical_fallback_page/arial121.png`）では1,601文字に対し旧 v1 と修正後 v1 が1,024誤り、旧 v2 が1,072、修正後 v2 が1,050。部分領域向けの既存 fixture を含むため主評価に合算していない。

追加でカスケードを無効にして全10枚を比較した。v1 は242→236、v2 は236→241誤りで、官報 confirmation は両構成とも33→44誤り。縦列選択を直した時点の印刷物4枚でタイル2分割と上下左右2pxのパディングも試した。既定の誤り数は v1 が95、v2 が134。タイル分割は94と130、パディングは119と131で、入力別の悪化があったため一律適用を見送った。

印刷物の悪化が残るため既定モデルセットは v1 とした。比較表の4モデル構成のうち最少誤りの混合構成は両セットを取得して `--model-set v2 --det-model models/deim-s-1024x1024.onnx` で再現できる。印刷物や補助 fixture への一般化は未確認で、上の手書き画像は upstream が公開している例なので学習データとの重複は不明。今回追加した規則の閾値も同じ資料で評価した。全80回の主比較で CLI が正常終了し、trace の検出ステータスは `ok`。横段を使う官報は画素によるレイアウト選択を通る。

## 再実行

リポジトリルートから ONNX を有効にして、基準 `5f99251` と本 PR の release CLI を別々にビルドする。以下の `BASE` と `NEW` にはそれぞれの実行ファイルの絶対パスを指定する。測定環境は macOS arm64、CPU、ONNX Runtime 1.25.0。

```bash
EVAL=tmp/verify-upstream-v2
mkdir -p "$EVAL"/{images,truth}
cp tests/fixtures/eval/images/*.png "$EVAL/images/"
cp tests/fixtures/eval/truth/*.txt "$EVAL/truth/"
for direction in horizontal vertical; do
  src="tests/fixtures/${direction}_handwriting"
  cp "$src/page.png" "$EVAL/images/${direction}-handwriting.png"
  cp "$src/truth.txt" "$EVAL/truth/${direction}-handwriting.txt"
done
for name in confirmation-two-columns final-holdout-two-columns heldout-page; do
  cp "tests/fixtures/kanpo_layout/$name.png" "$EVAL/images/"
  cp "tests/fixtures/kanpo_layout/$name.txt" "$EVAL/truth/"
done
for version in v1 v2; do
  python3 tools/fetch_upstream_assets.py "$EVAL/$version" --version "$version"
done

export NDLOCR_INTRA_THREADS=1 NDLOCR_PARSEQ_PARALLELISM=1 RAYON_NUM_THREADS=1
run_case() {
  local binary="$1" label="$2" detector="$3" recognizer="$4" image
  local det=("$EVAL/$detector"/deim-s-*.onnx)
  local rec30=("$EVAL/$recognizer"/parseq-ndl-24x256-*.onnx)
  local rec50=("$EVAL/$recognizer"/parseq-ndl-24x384-*.onnx)
  local rec100=("$EVAL/$recognizer"/parseq-ndl-24x768-*.onnx)
  mkdir -p "$EVAL/$label"
  for image in "$EVAL/images/"*.png; do
    local name="${image##*/}"
    name="${name%.png}"
    "$binary" recognize-page --image "$image" \
      --det-model "${det[0]}" --model30 "${rec30[0]}" --model50 "${rec50[0]}" \
      --model "${rec100[0]}" --charset "$EVAL/v2/NDLmoji.yaml" \
      --output-txt "$EVAL/$label/$name.txt" --trace-json "$EVAL/$label/$name.json"
  done
}
run_case "$BASE" base-v1 v1 v1
run_case "$BASE" detector-v2 v2 v1
run_case "$BASE" recognizers-v2 v1 v2
run_case "$BASE" models-v2 v2 v2
run_case "$NEW" final-v1 v1 v1
run_case "$NEW" final-detector-v2 v2 v1
run_case "$NEW" final-recognizers-v2 v1 v2
run_case "$NEW" final-v2 v2 v2

for mode in none basic strict; do
  python3 tools/eval_ocr_metrics.py --truth-dir "$EVAL/truth" --require-all \
    --baseline-system base-v1 --normalize "$mode" --output-csv "$EVAL/$mode.csv" \
    --system "base-v1=$EVAL/base-v1" --system "detector-v2=$EVAL/detector-v2" \
    --system "recognizers-v2=$EVAL/recognizers-v2" --system "models-v2=$EVAL/models-v2" \
    --system "final-v1=$EVAL/final-v1" --system "final-v2=$EVAL/final-v2" \
    --system "final-detector-v2=$EVAL/final-detector-v2" \
    --system "final-recognizers-v2=$EVAL/final-recognizers-v2"
done
```
