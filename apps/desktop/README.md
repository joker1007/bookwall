# Bookwall Desktop

Linux (Wayland) 向けのネイティブビューア。Bookwall サーバーの OPDS フィードを参照するほか、ローカルの zip / cbz / epub / pdf / 画像ディレクトリを直接開ける。

## 技術スタック

- Rust + GTK4 / libadwaita (`relm4`)
- `crates/bookwall-core`: GTK 非依存のコア (形式判定、ページソース、リーダーロジック、OPDS、永続化)
- `crates/bookwall-pdf-poppler`: Poppler による PDF 描画 (コアの `PdfRenderer` の実装)
- `crates/bookwall-viewer`: GTK アプリケーション本体
- `crates/bookwall-test-support`: テスト用の HTTP / HTTPS サーバー
- EPUB は Android アプリと共有の foliate-js リーダー (`apps/shared/foliate`) を WebKitGTK 上で動かす。コアの `epub` モジュールがそのプロトコルと状態を持つ

## ビルド要件

- Rust 1.93 以上
- GTK 4.14 以上 / libadwaita 1.5 以上の開発パッケージ
- poppler-glib の開発パッケージ (PDF 対応。feature `poppler`)
- WebKitGTK 6.0 の開発パッケージ (EPUB 対応。feature `webkit`)

サーバーのパスワードは Secret Service (GNOME Keyring、KWallet など) に保存する (feature `keyring`)。

これらの feature は既定で有効で、`--no-default-features --features webkit` のように個別に外せる。

Poppler は GPL のため、既定の構成でビルドしたバイナリは GPL で配布することになる。

```sh
cargo build --release
cargo test       # UI テストは Wayland ディスプレイが必要 (ウィンドウは表示しない)
cargo test -p bookwall-viewer --test keyring -- --ignored   # 実際のキーリングに書き込む
cargo clippy --all-targets -- -D warnings
```

## インストール

```sh
make install                    # ~/.local にバイナリ、デスクトップエントリ、アイコンを置く
make install PREFIX=/usr/local
make uninstall
```

デスクトップエントリは cbz / zip / epub / pdf、画像、ディレクトリに関連付けるので、ファイルマネージャーの「このアプリで開く」から開ける。

## 使い方

```sh
bookwall-viewer                          # ライブラリウィンドウ
bookwall-viewer book.cbz other.epub      # 各パスをリーダーで直接開く
bookwall-viewer --page 12 --fullscreen book.pdf
bookwall-viewer scans/003.png            # 画像のあるディレクトリを 003.png から開く
bookwall-viewer scans/                   # ディレクトリ直下の画像をページとして開く
```

起動済みのインスタンスがある場合、新しいウィンドウはそのプロセスで開く。

## サーバー

ライブラリウィンドウから OPDS サーバーを登録する。認証は Basic 認証と API トークン (Bearer) に対応し、自己署名証明書はサーバーごとに許可できる。許可と認証情報はそのサーバーのホストとポートにだけ適用され、フィードが指す別ホストには使わない。

登録したサーバーを開くとカタログを辿れる。グリッド表示とリスト表示を切り替えられ、並び替えとフィードが提供する絞り込みに対応する。ページ単位で配信される書籍 (OPDS-PSE) はページを順次取得して読み、EPUB はダウンロードしてから開く。取得したページ、表紙、EPUB はディスクにキャッシュし、上限 (2 GiB) を超えると古いものから削除する。

Bookwall サーバーとは読書位置 (ページ、EPUB は CFI) を同期する。開くときはこの端末とサーバーのうち先まで読んだ位置から再開し、読み進めるとサーバーへ送る。書籍を右クリックするとお気に入りやコレクションに追加できる。

最後のページからさらに進むと次の本を開く。サーバーの書籍はフィードの並び順で次の本、ローカルの書籍は同じディレクトリの次の本になる。

## データの保存先

- 読書位置、書籍ごとの設定、EPUB の表示設定、登録したサーバー: `$XDG_DATA_HOME/bookwall/bookwall.db` (SQLite)
- サーバーから取得したページ、表紙、EPUB のキャッシュ: `$XDG_CACHE_HOME/bookwall/remote`
- サーバーのパスワードとトークン: デスクトップのキーリング。キーリングを使えない環境では起動中だけ保持する
- クリック操作とキー割り当て: `$XDG_CONFIG_HOME/bookwall/config.toml`

## 設定ファイル

```toml
# 左右のクリック領域の動作。左→右読みでの配置で書き、右→左読みでは左右が入れ替わる。
# none / toggle-menu / previous / next / previous-single / next-single /
# previous-continuous / next-continuous
[click_zones]
left = "previous"
right = "next"

# アクションごとのキー (GTK のアクセラレータ表記)。書いたアクションだけ既定値を置き換える。
[keys]
next-page = ["space", "j"]
toggle-fullscreen = "F11"
show-thumbnails = []          # 割り当てなし
```

クリック領域はリーダーの設定パネルからも変更できる。キーを割り当てられるアクション名と既定値は `crates/bookwall-viewer/src/app.rs` の `DEFAULT_ACCELS` を参照。

## テスト方針

コアは単体テスト、UI は Robot パターン (`crates/bookwall-viewer/tests/robot`) で検証する。Robot は GAction とコンポーネントの状態を通してアプリを操作し、ウィンドウを画面に出さずに動く。

## 実装フェーズ

- Phase 1: workspace 基盤、CLI、ウィンドウ管理、CI、Robot テスト基盤 ✅
- Phase 2: ローカル画像リーダー (zip / cbz / 画像ディレクトリ / 単体画像)、キー・マウス操作、ページ先読みキャッシュ、書籍ごとの位置と設定の保存 ✅
- Phase 3: 見開き・オフセット調整、表示モード (全体 / 高さ合わせ / 横長分割)、ズーム、ページスライダーとプレビュー、サムネイル一覧、クリック領域とキー割り当てのカスタマイズ ✅
- Phase 4: ローカル PDF (ページ描画、目次ジャンプ) ✅
- Phase 5: ローカル EPUB (配色・文字サイズ・縦書き/横書きの設定、目次、位置の保存) ✅
- Phase 6: サーバーの登録・編集・削除と接続テスト、OPDS クライアント ✅
- Phase 7: カタログの参照 (グリッド / リスト、並び替え、絞り込み、サーバー側の進捗表示)、PSE ストリーミングリーダー、ディスクキャッシュ ✅
- Phase 8: 読書位置の同期、お気に入りとコレクションへの追加、次の本への巻送り ✅
- Phase 9: デスクトップエントリとアイコン、インストール手順 ✅
