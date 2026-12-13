# Bookwall Desktop

Linux (Wayland) 向けのネイティブビューア。Bookwall サーバーの OPDS フィードを参照するほか、ローカルの zip / cbz / epub / pdf / 画像ディレクトリを直接開ける。

## 技術スタック

- Rust + GTK4 / libadwaita (`relm4`)
- `crates/bookwall-core`: GTK 非依存のコア (形式判定、ページソース、リーダーロジック、OPDS、永続化)
- `crates/bookwall-viewer`: GTK アプリケーション本体

## ビルド要件

- Rust 1.93 以上
- GTK 4.14 以上 / libadwaita 1.5 以上の開発パッケージ

```sh
cargo build --release
cargo test       # UI テストは Wayland ディスプレイが必要 (ウィンドウは表示しない)
cargo clippy --all-targets -- -D warnings
```

## 使い方

```sh
bookwall-viewer                          # ライブラリウィンドウ
bookwall-viewer book.cbz other.epub      # 各パスをリーダーで直接開く
bookwall-viewer --page 12 --fullscreen book.pdf
bookwall-viewer scans/003.png            # 画像のあるディレクトリを 003.png から開く
bookwall-viewer scans/                   # ディレクトリ直下の画像をページとして開く
```

起動済みのインスタンスがある場合、新しいウィンドウはそのプロセスで開く。

## データの保存先

- 読書位置と書籍ごとの設定: `$XDG_DATA_HOME/bookwall/bookwall.db` (SQLite)

## テスト方針

コアは単体テスト、UI は Robot パターン (`crates/bookwall-viewer/tests/robot`) で検証する。Robot は GAction とコンポーネントの状態を通してアプリを操作し、ウィンドウを画面に出さずに動く。

## 実装フェーズ

- Phase 1: workspace 基盤、CLI、ウィンドウ管理、CI、Robot テスト基盤 ✅
- Phase 2: ローカル画像リーダー (zip / cbz / 画像ディレクトリ / 単体画像)、キー・マウス操作、ページ先読みキャッシュ、書籍ごとの位置と設定の保存 ✅
