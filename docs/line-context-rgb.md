# 行の包含と欠落を判定する実モデル試験の入力

両試験は同じ 164×37 の画素から、閾値によって異なる DEIM 検出と PARSeq の
認識結果を検証する。モデルに渡す RGB8 を従来の成功時と同じ値に固定し、
矩形、本文、信頼度フィルタの期待値は維持する。

PR #31 の Linux と macOS で、検出閾値 0.25 の矩形が [10, 8, 151, 28] から
画像全体に変化した。image 0.25.10 で zune-jpeg 0.5.15 / zune-core 0.5.4 と
0.5.19 / 0.5.6 を切り替えると、同じ JPEG の39画素が最大1階調異なり、後者で
同じ2件の失敗を再現した。

tests/fixtures/repeated_glyph/corpus.zip の images/mixed_a1_n04_mincho_jpeg75.jpg
を前者で image::load_from_memory、into_rgb8 の順に処理し、同じディレクトリに
PNG として保存する。行優先 RGB8 の SHA-256 は
`90074eeb0f4f9f65fa2018d5387f30b21ad1349e7dc9a7fb3e2c9ef1900ae008`。
元の JPEG とコーパスのデコード試験は維持する。両依存構成で実モデル試験を再実行する。
