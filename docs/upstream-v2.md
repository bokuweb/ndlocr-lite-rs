# NDLOCR-Lite 2.0.0 取り込み仕様

## Phase 1　公式モデルの取得と CLI

2026-11-24 公開の [2.0.0](https://github.com/ndl-lab/ndlocr-lite/releases/tag/2.0.0)（`1f3adc7`）を固定する。公式公開先の DEIM、PARSeq 30・50・100 と、固定タグの文字集合・ライセンス通知を既存のハッシュ検証付き取得手順で扱う。旧版の取得・再検証も継続できるようにする。

`--model-set v2` を `detect`、`recognize`、`recognize-page` に追加する。未指定のモデルと文字集合を取得スクリプトの出力名から解決し、明示的なモデル・文字集合の指定を優先する。ライブラリには引き続き明示的なパスを渡せる。単行推論は従来どおり PARSeq 100 を使用する。

## Phase 2　評価と採否

基準は Rust `5f99251` と 1.3.1 と同一の固定済み資産。実 CLI の設定を固定して、DEIM 単独、PARSeq 30・50 単独、両方の置換を比較する。100 と文字集合は両版で同じ SHA-256。比較対象は同梱評価5枚、縦書き・横書きの公式手書きサンプル各1枚、既存の官報2段2枚、官報の既存全ページ1枚。正解は既存の転記を使用する。補助比較の入力は個別に報告する。実行前に画像と正解を固定し、変更ごとに同一入力を使う。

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
run_case "$NEW" final-v2 v2 v2

for mode in none basic strict; do
  python3 tools/eval_ocr_metrics.py --truth-dir "$EVAL/truth" --require-all \
    --baseline-system base-v1 --normalize "$mode" --output-csv "$EVAL/$mode.csv" \
    --system "base-v1=$EVAL/base-v1" --system "detector-v2=$EVAL/detector-v2" \
    --system "recognizers-v2=$EVAL/recognizers-v2" --system "models-v2=$EVAL/models-v2" \
    --system "final-v1=$EVAL/final-v1" --system "final-v2=$EVAL/final-v2"
done
```

### 横書き短モデルの途中停止

別の横書き手書きでは、PARSeq 30 が高信頼の仮名5字で停止し、50・100 は同じ先頭を維持して残りを認識した。30 入力の縦横比の4分の3以上の横長 crop、信頼度0.95以上の仮名4〜6字、安全に独立した行だけを対象とする。50・100 が同じ先頭と同じ長さを出し、どちらも信頼度0.95以上、仮名だけの後続が8〜20字かつ位置ごとの一致が75%以上の場合に限り、信頼度が高い方を選ぶ。二つの結果を混ぜて新しい文字列は作らない。
