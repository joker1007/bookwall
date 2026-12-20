# Bookwall Desktop

[English README](./README.md)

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

EPUB は配色、フォント、文字の大きさ、文字の方向を変えられる。設定画面 (Ctrl+,) では、初めて開く本のリーダー設定と EPUB の表示設定を変更できる。

## サーバー

ライブラリウィンドウから OPDS サーバーを登録する。認証は Basic 認証と API トークン (Bearer) に対応し、自己署名証明書はサーバーごとに許可できる。許可と認証情報はそのサーバーのホストとポートにだけ適用され、フィードが指す別ホストには使わない。サーバーを自動接続に設定すると、起動時にそのカタログを開く。

登録したサーバーを開くとカタログを辿れる。サイドバー (F9 で表示を切り替え) から、Web クライアントと同じくカタログの各セクションとサーバーのライブラリを開ける。グリッド表示とリスト表示を切り替えられ、並び替えとフィードが提供する絞り込みに対応する。ページ単位で配信される書籍 (OPDS-PSE) はページを順次取得して読み、EPUB はダウンロードしてから開く。CBZ はページを取得しながら裏でファイル全体もダウンロードし、届いた時点でファイルから読むよう切り替える。取得したページ、表紙、書籍ファイルはディスクにキャッシュし、上限 (既定 10 GiB、設定ファイルで変更可) を超えると古いものから削除する。ヘッダーバーにキャッシュの使用量を表示し、ファイルがキャッシュにある書籍にはチェックマークを付ける。

Bookwall サーバーとは読書位置 (ページ、EPUB は CFI) を同期する。開くときはこの端末とサーバーのうち先まで読んだ位置から再開し、読み進めるとサーバーへ送る。書籍はクリックで選択し、ダブルクリックか Enter で開く。複数の書籍を選んでまとめてお気に入りやコレクションに追加できる。書籍の詳細ページではメタデータとシリーズの他の巻を表示し、著者やシリーズのフィードへ移動できる。選択中の書籍の詳細はフィードの横のパネルにも表示できる。

最後のページからさらに進むと次の本を開く。サーバーの書籍はシリーズに属していればシリーズの次の巻、属していなければフィードの並び順で次の本、ローカルの書籍は同じディレクトリの次の本になる。

## データの保存先

- 読書位置、書籍ごとの設定、EPUB の表示設定、登録したサーバー: `$XDG_DATA_HOME/bookwall/bookwall.db` (SQLite)
- サーバーから取得したページ、表紙、EPUB のキャッシュ: `$XDG_CACHE_HOME/bookwall/remote`
- サーバーのパスワードとトークン: デスクトップのキーリング。キーリングを使えない環境では起動中だけ保持する
- クリック操作、キー割り当て、キャッシュ上限: `$XDG_CONFIG_HOME/bookwall/config.toml`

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

# サーバーから取得したページ、表紙、書籍ファイルに使うディスク容量 (GiB、既定 10)
[cache]
size_gib = 10
```

クリック領域はリーダーの設定パネルからも変更できる。ヘッダーバーのキーボードのボタンか Ctrl+? で、いま有効なショートカットの一覧を表示できる。キーを割り当てられるアクション名と既定値は `crates/bookwall-viewer/src/app.rs` の `DEFAULT_ACCELS` を参照。

## テスト方針

コアは単体テスト、UI は Robot パターン (`crates/bookwall-viewer/tests/robot`) で検証する。Robot は GAction とコンポーネントの状態を通してアプリを操作し、ウィンドウを画面に出さずに動く。
