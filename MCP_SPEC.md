# DeskMelt MCP 仕様書

`deskmelt-mcp` は、AI ツール（MCP クライアント）から許可されたリモートウィンドウやディスプレイを操作するための Model Context Protocol（MCP）サーバである。本ドキュメントでは、起動・登録方法、設定 JSON の書式、セキュリティポリシー、プロトコル仕様、および全 30 ツールの入出力仕様を定義する。

---

## 1. 概要とアーキテクチャ

- **バイナリ名 / パッケージ名**: `deskmelt-mcp`（バージョン `0.9.5`）
- **トランスポート**: 標準入力 / 標準出力（stdio）上の改行区切り JSON-RPC 2.0
- **ログ・警告出力**: 標準エラー出力（`stderr`）のみに出力し、`stdout` の JSON-RPC ストリームとは分離する
- **対応 MCP プロトコルバージョン**:
  - `2025-11-25`（最新・クライアント提示バージョンが非対応または省略時の既定）
  - `2025-06-18`
  - `2025-03-26`
  - `2024-11-05`
- **Server Capabilities**:
  - `tools`: `{ "listChanged": false }`
  - `resources/list` および `prompts/list` は空配列を返す
  - `ping` は `{}` を返す
- **接続モデル**:
  - DeskMelt クライアント GUI を起動しておく必要はない。MCP クライアントが `deskmelt-mcp` を子プロセスとして起動する。
  - DeskMelt サーバへの接続は**遅延接続（lazy）**で行われる。`servers` ツールは接続を張らずに設定と現在の状態のみを返し、その他のサーバ操作ツールが呼ばれた時点で対象サーバへ TLS + ペアリングコードで接続する。
  - 複数のサーバを 1 つの `config.json` に定義して同時に扱える。
  - ハンドシェイク時のクライアント識別情報: `deviceName = "DeskMelt MCP"`、`acceptsVideoCanvas = false`、`playsAudio = false`、`supportsHevc = false`、`mainDisplayScale = 2.0`、`sharesClipboard = true`、`transfersFiles = true`、`showsRemoteNotifications = true`。

### セキュリティとプライバシー設計

1. **Allowlist 強制**: サーバごとに `allow.apps` または `allow.titles` を設定しない限り、ウィンドウの一覧表示・スクリーンショット・UI ツリー取得・入力操作はすべて拒否される。
2. **秘密情報の保護**: ペアリングコードはエラーメッセージ、接続状態、ログ、`server_logs` の出力から `[REDACTED]` に置換される。
3. **非アクティブ読み取りの原則**: スクリーンショット、`snapshot`、`menu` などの読み取り系操作はリモートウィンドウを前面に出さない（例外: Windows サーバで WinUI 系アプリなどの動的サブメニューを読む場合のみ。詳細は `menu` ツールの節を参照）。
4. **パスワード欄の保護**: `AXSecureTextField` 等の機密テキスト欄の値はサーバ側でマスク／除外され、MCP から読み取られない。また、macOS で Secure Event Input が有効な間は、入力系ツールの結果に `warning` フィールドが付与される。
5. **管理者の操作は対象外**: Windows サーバで管理者として動くウィンドウの操作と、ユーザー アカウント制御の確認への応答は、サーバの設定で許可されていても MCP からはできない。そのような間の入力系ツールの結果には、その旨の `warning` が付与される。

---

## 2. 実行バイナリと CLI 仕様

### バイナリの配置場所

- **macOS**: `DeskMelt.app/Contents/Helpers/deskmelt-mcp`
- **Windows**: `deskmelt.exe` と同じディレクトリにある `deskmelt-mcp.exe`

### コマンドライン引数

```text
deskmelt-mcp [--config <path>]
deskmelt-mcp --print-config-path | --init-config | --check [--config <path>]
```

| オプション | 短縮形 | 説明 |
|---|---|---|
| `--config <path>` | `-c <path>` | 使用する設定 JSON ファイルのパスを明示する。省略時は OS 既定パスを使用する。 |
| `--print-config-path` | — | 使用する設定ファイルのパスを標準出力に表示して終了する。 |
| `--init-config` | — | 設定ファイルが存在しない場合のみテンプレートを作成する（既存ファイルは変更しない）。Unix 系ではパーミッション `0600` で作成する。 |
| `--check` | — | 設定 JSON の構文検証、正規表現の検証、および各サーバのペアリングコード解決可否をサーバへ接続せずに検査し、結果を標準出力に表示して終了する（成功時は終了コード `0`、失敗時は非 `0`）。ペアリングコード自体は出力しない。 |
| `--help` | `-h` | バージョンとヘルプを表示して終了する。 |
| `--version` | `-V` | バージョンを表示して終了する。 |

`--print-config-path`、`--init-config`、`--check` は互いに排他であり、同時に 2 つ以上指定するとエラーになる。動作モードフラグを指定しない場合は stdio MCP サーバとして起動する。

---

## 3. MCP クライアント（AI ツール）側での設定 JSON の書き方

MCP サーバを利用するには、AI ツール側に `deskmelt-mcp` の起動方法を登録する。DeskMelt アプリ内の **設定 › MCP** 画面からも登録用コマンドおよび JSON をコピーできる。

### Claude Desktop / Cursor / 汎用 `mcpServers` JSON 形式

MCP クライアント設定ファイル（例: Claude Desktop の `claude_desktop_config.json`、プロジェクトの `.mcp.json` 等）の `mcpServers` に以下を追加する。

#### macOS（既定の設定ファイルを使う場合）

```json
{
  "mcpServers": {
    "deskmelt": {
      "command": "/Applications/DeskMelt.app/Contents/Helpers/deskmelt-mcp"
    }
  }
}
```

#### Windows（既定の設定ファイルを使う場合）

JSON 文字列内ではバックスラッシュを `\\` とエスケープする。

```json
{
  "mcpServers": {
    "deskmelt": {
      "command": "C:\\Program Files\\DeskMelt\\deskmelt-mcp.exe"
    }
  }
}
```

#### 設定ファイルパスや環境変数を渡す場合

`code` に `{ "env": "..." }` を使う場合や、既定以外の `config.json` を使う場合は、`args` と `env` を併記する。

```json
{
  "mcpServers": {
    "deskmelt": {
      "command": "/Applications/DeskMelt.app/Contents/Helpers/deskmelt-mcp",
      "args": [
        "--config",
        "/path/to/custom-deskmelt-mcp.json"
      ],
      "env": {
        "DESKMELT_MYPC_CODE": "7KQ2-M9XD"
      }
    }
  }
}
```

> **注意**: ペアリングコードを直書きしたファイル（`value` 指定や `env` を含む `.mcp.json`）は、Git リポジトリ等へコミットしないこと。

### Claude Code 向け CLI 登録コマンド

#### macOS

```sh
claude mcp add deskmelt -- /Applications/DeskMelt.app/Contents/Helpers/deskmelt-mcp
```

パスにスペースや非 ASCII 文字が含まれる場合はシングルクォートで囲む。既定以外の設定ファイルを指定する場合は `--config` を続ける。

```sh
claude mcp add deskmelt -- '/Applications/DeskMelt.app/Contents/Helpers/deskmelt-mcp' --config /path/to/config.json
```

#### Windows（PowerShell / cmd）

```bat
claude mcp add deskmelt -- C:\Path\To\deskmelt-mcp.exe
```

スペース等が含まれる場合はダブルクォートで囲む。

```bat
claude mcp add deskmelt -- "C:\Program Files\DeskMelt\deskmelt-mcp.exe"
```

---

## 4. `deskmelt-mcp` 設定ファイル（`config.json`）の書き方

### 設定ファイルの既定パス

| OS | 既定パス |
|---|---|
| macOS | `~/Library/Application Support/DeskMelt/MCP/config.json` |
| Windows | `%APPDATA%\DeskMelt\MCP\config.json` |
| その他 Unix | `$XDG_CONFIG_HOME/deskmelt/mcp/config.json`（未設定時は `~/.config/deskmelt/mcp/config.json`） |

- Unix 系 OS でグループまたは他者の読み書き権限（`mode & 0o077 != 0`）が付いている場合、`deskmelt-mcp` は起動時・リロード時・`--check` 時に `0600`（`chmod 600`）を推奨する警告を出す。
- `--init-config` が生成する初期テンプレートは次のとおりである（サーバ 0 件の状態で生成され、そのままではどのサーバにも接続できない）。

```json
{
  "servers": [],
  "maxImageDimension": 1568
}
```

### ホットリロード（自動再読み込み）

ツール（`tools/call`）が呼ばれるたびに `config.json` の内容変化を確認し、変更があれば自動で再読み込みする。

- `host`・`port`・`code` が変わらないサーバは、既存の TCP/TLS 接続を維持したまま `allow` や安全フラグを即時更新する。新しい `allow` や `allowDisplays` で許可を外されたウィンドウ（およびその子ダイアログ）のストリームは即座に停止され、キャッシュも破棄される。
- `host`・`port`・`code` が変更されたサーバ、および設定から削除されたサーバは切断（`release`）される。
- 更新後の JSON が不正な場合、そのツール呼び出しはエラーを返し、直前の設定は上書きされない。

### トップレベルスキーマ

すべてのキー名は **camelCase** である。

| フィールド | 型 | 必須 | 既定値 | 説明 |
|---|---|---|---|---|
| `servers` | `ServerConfig[]` | 任意 | `[]` | 接続対象とする DeskMelt サーバの配列。空の場合は起動時に警告が出る。 |
| `maxImageDimension` | `integer` (`u32`) | 任意 | `1568` | スクリーンショットの長辺ピクセル上限。`0` はエラー（`screenshot` ツール側の `max_dimension` で個別上書き可能）。 |

### `servers[]`（`ServerConfig`）スキーマ

| フィールド | 型 | 必須 | 既定値 | 説明 |
|---|---|---|---|---|
| `name` | `string` | **必須** | — | サーバの識別名。前後の空白を除いた状態で空文字不可、かつ `servers` 内で一意である必要がある。ツール引数 `server` に指定する名前。 |
| `host` | `string` | **必須** | — | 接続先のホスト名または IP アドレス（例: Tailscale ホスト名 `my-pc`、`100.x.y.z`、`localhost`）。空白のみは不可。 |
| `port` | `integer` (`u16`) | 任意 | `47800` | サーバの待受ポート番号。`0` は不可（`1..=65535`）。 |
| `code` | `CodeSource` | **必須** | — | ペアリングコードの取得元。下記 3 形式のいずれか 1 つを指定する。 |
| `allow` | `AllowConfig` | 任意 | `{"apps":[],"titles":[]}` | 操作・閲覧を許可するウィンドウ／アプリの条件。 |
| `readOnly` | `boolean` | 任意 | `false` | `true` の場合、あらゆる入力・状態変更・起動・クリップボード書込・通知起動・ファイル送信・破棄操作を禁止する。 |
| `allowDestructive` | `boolean` | 任意 | `false` | `true` かつ `readOnly: false` の場合のみ、`close_window`、`quit_app`、`unlock` を許可する。 |
| `allowDisplays` | `boolean` | 任意 | `false` | `true` の場合、ディスプレイ全体の疑似ウィンドウ（`displayID` あり）の一覧表示および読み取り（`screenshot` / `record` / `snapshot`）を許可する。 |
| `allowDisplayInput` | `boolean` | 任意 | `false` | `true` かつ `allowDisplays: true` かつ `readOnly: false` の場合のみ、ディスプレイストリームへのポインタ・キーボード・ドロップ入力を許可する。`allowDisplays: false` のまま `true` にすると警告が出る。 |
| `allowServerLogs` | `boolean` | 任意 | `false` | `true` の場合、`server_logs` ツールによるサーバ自身のログ閲覧を許可する（`readOnly: true` でも利用可能）。ログには allowlist 外のウィンドウ名やエラーが含まれる可能性があるため既定で無効。 |

### `code`（`CodeSource`）の書き方

次のいずれか 1 つのオブジェクト形式で記述する。空白文字のみのコードは無効となる。

1. **OS の資格情報ストアを参照する（推奨）**
   ```json
   "code": { "keychain": true }
   ```
   この PC の DeskMelt GUI クライアントで一度該当サーバへ接続し、保存されたペアリングコードを読み出す。`"keychain": false` はエラーになる。
   - **macOS Keychain**: サービス名 `com.dmng.deskmelt.DeskMeltClient.pairingCode`、アカウント名 `<host>:<port>`
   - **Windows 資格情報マネージャー**: 汎用資格情報ターゲット名 `DeskMeltClient/<host>:<port>`
   - Linux 等その他の OS では `{ "keychain": true }` は非対応。

2. **環境変数から読み取る**
   ```json
   "code": { "env": "DESKMELT_MYPC_CODE" }
   ```
   `deskmelt-mcp` プロセス起動時の環境変数（または MCP クライアント側の `env` ブロックで渡した変数）を参照する。

3. **設定ファイル内に直接記述する**
   ```json
   "code": { "value": "7KQ2-M9XD" }
   ```
   手軽にテストできるが、ファイル権限管理（`chmod 600`）に注意すること。

### `allow`（`AllowConfig`）の書き方と判定ルール

```json
"allow": {
  "apps": ["com.apple.TextEdit", "notepad.exe"],
  "titles": ["^Scratch", "(メモ帳|Notepad)$"]
}
```

| フィールド | 型 | 必須 | 既定値 | 説明 |
|---|---|---|---|---|
| `apps` | `string[]` | 任意 | `[]` | 許可するアプリの識別子または名前のリスト（大文字・小文字を区別しない完全一致、またはパスのベースネーム一致）。 |
| `titles` | `string[]` | 任意 | `[]` | 許可するウィンドウタイトルの正規表現リスト。配列内のいずれか 1 つに部分一致すれば合致とみなす（完全一致には `^...$` を使用）。 |

- **判定ルール**:
  - `apps` と `titles` の**両方が空**（かつ `allowDisplays: false`）の場合、そのサーバでは**一切のウィンドウが見えず操作もできない**（設定検証時に警告が出力される）。
  - **片方のみ指定**: 指定した側の条件に合致するウィンドウを許可する。
  - **両方指定**: `apps` のいずれかに一致し、**かつ** `titles` のいずれかに一致するウィンドウのみを許可する（AND 条件）。
- **`apps` の照合仕様**:
  - macOS サーバ: バンドル ID（例: `com.apple.TextEdit`）または `appName`（例: `TextEdit`）。
  - Windows サーバ: 実行ファイルパス（例: `C:\Windows\System32\notepad.exe`）、そのベースネーム（例: `notepad.exe`）、AUMID、または `appName`。
  - `apps`、`launch_app`、`quit_app`、`notifications`、`open_notification` の権限判定も `allow.apps` を使用する（`allow.titles` のみ指定して `allow.apps` が空の場合、起動可能なアプリ一覧や通知は空になる）。
- **`titles` の正規表現仕様**:
  - Unicode スカラー値単位の線形時間 NFA エンジンで評価される。
  - 使用可能な構文: リテラル、`.`（`\n` 以外）、`^`、`$`, `*`, `+`, `?`, 非貪欲量指定子（`*?`, `+?`, `??`）、反復（`{m}`, `{m,}`, `{m,n}`、上限 1000）、選択 `|`、グループ `(...)` / `(?:...)`、大文字小文字無視フラグ `(?i)` / `(?-i)` / `(?i:...)`、文字クラス `[abc]` / `[a-z]` / `[^...]`、エスケープ（`\d`, `\D`, `\w`, `\W`, `\s`, `\S`, `\n`, `\r`, `\t`, `\.` 等）。
  - 無効な正規表現を書くと起動時・リロード時・`--check` 時にエラーとなる。

### `config.json` 設定例

#### 例 1: 最小構成（Windows PC 上のメモ帳のみを許可、コードは資格情報ストア）

```json
{
  "servers": [
    {
      "name": "my-pc",
      "host": "my-pc",
      "code": { "keychain": true },
      "allow": {
        "apps": ["notepad.exe"]
      }
    }
  ]
}
```

#### 例 2: 複数サーバ・詳細ポリシー構成

```json
{
  "maxImageDimension": 1568,
  "servers": [
    {
      "name": "mac-mini",
      "host": "mac-mini.tailnet-xxxx.ts.net",
      "port": 47800,
      "code": { "keychain": true },
      "allow": {
        "apps": ["com.apple.TextEdit", "com.apple.Terminal"],
        "titles": ["^Work - "]
      },
      "readOnly": false,
      "allowDestructive": true,
      "allowDisplays": false,
      "allowDisplayInput": false,
      "allowServerLogs": true
    },
    {
      "name": "win-box",
      "host": "100.64.0.12",
      "port": 47801,
      "code": { "env": "DESKMELT_WINBOX_CODE" },
      "allow": {
        "apps": ["notepad.exe", "Code.exe"]
      },
      "readOnly": true,
      "allowDisplays": true,
      "allowDisplayInput": false,
      "allowServerLogs": false
    }
  ]
}
```

- 上記 `mac-mini` では、`TextEdit` または `Terminal` のうちタイトルが `Work - ` で始まるウィンドウのみ閲覧・操作でき、`close_window` / `quit_app` / `server_logs` も許可される。
- 上記 `win-box` では、ディスプレイ全体を含む画面・要素ツリー読み取りのみ許可され、あらゆる操作（`click`, `type`, `launch_app` 等）は拒否される。

---

## 5. 共通動作仕様

### サーバの自動選択（`server` 引数）

`servers` 以外のサーバ対象ツールでは `server` 引数は任意である。
- 設定されたサーバが **1 台のみ** で `server` を省略した場合、そのサーバが自動選択される。
- 設定されたサーバが **2 台以上** の場合、`server` の指定は必須となる（省略するとエラー）。
- サーバが 0 台の場合はエラーとなる。

### 座標系（`(x, y)` と `(nx, ny)`）

ポインタ操作やスクリーンショットの切り抜き、要素探索では 2 種類の座標系を扱う。

1. **ピクセル座標 `(x, y)`**:
   - 対象ウィンドウで**最後に取得した `screenshot`（または `screenshot: true` 付き操作）の画像**のピクセル座標系（左上原点 `0..imageWidth`, `0..imageHeight`）。
   - 前回の `screenshot` で `max_dimension` による縮小や `region` による切り抜きが行われていた場合、`(x, y)` もその縮小・切り抜き後の画像を基準に解釈され、内部で元のウィンドウ全体の正規化座標へ逆変換される。
   - 対象ウィンドウのスクリーンショットをまだ一度も撮っていない状態で `(x, y)` を指定するとエラーになる。
   - 操作結果 JSON の `pixelBasis`（`{ "imageWidth": ..., "imageHeight": ... }`）に、座標解釈に使われた画像サイズが返る。

2. **正規化座標 `(nx, ny)`**:
   - ウィンドウ全体を `0.0..=1.0` とする比率座標（左上 `(0.0, 0.0)`、右下 `(1.0, 1.0)`）。
   - スクリーンショットの取得履歴や解像度に依存しない。
   - `(x, y)` と `(nx, ny)` を混在・同時指定することはできない。

### UI 要素の指定方法（`ref` / `selector` / `hitElement`）

プロトコル 20 以降に対応したサーバ（`servers` 出力で `uiElementsSupported: true`）では、アクセシビリティ / UI Automation 要素ツリーを使った操作が可能である。

- **`ref`（例: `"e1"`, `"1"`）**:
  - `snapshot` 呼び出し時に取得・キャッシュされたツリー内のノード ID。先頭の `e` は省略しても内部で補完される。
  - 次のいずれかが起きるとキャッシュは無効になる: 再度の `snapshot` 呼び出し、ストリームの再バインド（`Rebind`）、ウィンドウ位置またはサイズの `0.5` ポイント超の変化、設定リロードによる権限剥奪。
- **`selector`（`{ role?, name?, identifier? }`）**:
  - 事前の `snapshot` なしで（実行時にライブスナップショットを取得して）最も一致度の高い要素を 1 つ選ぶ。3 フィールドのうち少なくとも 1 つが必須。
  - スコアリング規則:
    - `role`: 指定時は大文字・小文字を無視した完全一致が必須。
    - `identifier`: 指定時は完全一致で `+4`、大文字・小文字無視一致で `+2`（不一致は除外）。
    - `name`: 指定時は完全一致で `+4`、大文字・小文字無視一致で `+2`（不一致は除外）。
    - 加点: `isEnabled == true` なら `+2`、`actions` が空でなければ `+1`。
- **`hitElement`**:
  - 座標指定（`x/y` または `nx/ny`）で `click`・`move`・`drag`（開始点）を実行すると、操作対象点にある最深の UI 要素を非破壊プローブ（タイムアウト 600 ms）し、識別情報・利用可能アクション・再利用用 `selector`・`hint` を返す（無名汎用コンテナのみのときは省略）。

### 子ウィンドウ（ダイアログ）の権限継承

許可されたウィンドウが開いたモーダルダイアログやシートなどの子ウィンドウ（ストリーム開始時に親ストリームが記録されたもの）は、その親チェーンの最上位にある祖先ウィンドウが現在も `allow` によって許可されている間のみ、一覧表示（`windows`）・読み取り・入力操作を継承して許可される。親が閉じられるか、設定リロードで親が `allow` から外れると継承アクセスも失効する。

> **注意**: `close_window` は `allow` ルールに直接一致するウィンドウのみ許可され、継承のみの子ウィンドウやディスプレイストリームには使えない。

### エラー表現と画像レスポンス

- **JSON-RPC レベルエラー**（不正 JSON、未対応メソッド、パラメータ型エラー、ツール実行パニック）:
  - `-32700` Parse error / `-32600` Invalid Request / `-32601` Method not found / `-32602` Invalid params / `-32603` Internal error
- **ツールレベルエラー**:
  - JSON-RPC としては成功応答を返し、`result` 内に `"isError": true` と `"content": [{ "type": "text", "text": "<エラー理由>" }]` を含める。
- **画像を伴う成功応答**（`screenshot`、`clipboard` の PNG 取得、`screenshot: true` を付けた入力ツール）:
  - `content[0]`: `{ "type": "text", "text": "<整形済み JSON 文字列>" }`
  - `content[1]`: `{ "type": "image", "data": "<Base64 PNG>", "mimeType": "image/png" }`

### 保持上限とタイムアウト

| 項目 | 上限 / 値 |
|---|---|
| メモリ内スクリーンショット保持数（`shotId`） | 最新 **64** 枚（古いものから FIFO で破棄）。別名 `"latest"`（最新）、`"previous"`（1つ前）が使用可能 |
| 受信通知バッファ上限 | 最新 **100** 件 |
| 録画（`record`）最大サイズ / 秒数 | **256 MiB**（超過時は `truncated: true`） / **0.1〜60.0** 秒 |
| クリップボード送信最大サイズ | **8 MiB**（`8,388,608` バイト） |
| `snapshot` `max_nodes` 上限 | **2000** |
| `screenshot_delay_ms` 上限 | **5000 ms**（指定値でクランプ） |
| 接続タイムアウト | 12 秒 |
| ウィンドウ一覧・要素ツリー・要素アクションタイムアウト | 5 秒（要素プローブは 600 ms） |
| ストリームオープンタイムアウト | 10 秒 |
| アプリ起動待ち（`launch_app`）タイムアウト | 10 秒 |
| スクリーンショットタイムアウト | 15 秒 |
| メニューバー / サブメニュー取得タイムアウト | 2.5 秒 |
| サーバログ取得（`server_logs`）タイムアウト | 1〜20 秒（既定 15 秒） |
| ファイル転送（`send_files`）タイムアウト | 60 秒 |

---

## 6. MCP ツールリファレンス（全 30 ツール）

### 6.1 サーバ・ウィンドウ・アプリ探索

#### `servers`
設定済み DeskMelt サーバの一覧、接続状態、機能情報、安全ポリシーフラグを返す。接続自体は開始しない。

- **Annotations**: `readOnlyHint: true`
- **引数**: なし（`{}`）
- **戻り値（`servers[]` 各要素）**:
  - `name` (`string`), `host` (`string`), `port` (`number`)
  - `state` (`string`): `"disconnected"`, `"connecting"`, `"connected"`, `"reconnecting (attempt N)"`, `"failed: ..."`, `"closed"`
  - `platform` (`"macOS" | "windows" | null`): 未接続時は `null`
  - `uiElementsSupported` (`boolean`): プロトコル 20 以降で `true`
  - `sessionState` (`object | null`): `{ isScreenLocked, isOnConsole, isSecureInputActive? }`
  - `serverBuild` (`object | null`): 接続済みかつサーバ対応時に `{ appVersion, executableSize?, executableModifiedAt?, startedAt? }`
  - `readOnly`, `allowDestructive`, `allowDisplays`, `allowDisplayInput`, `allowServerLogs` (`boolean`)
  - `openWindows` (`number`): 現在開いているストリーム数

#### `windows`
許可リスト（`allow` / `allowDisplays` / 開いている継承子ウィンドウ）に合致するウィンドウ一覧を返す。

- **Annotations**: `readOnlyHint: true`
- **引数**:
  - `server` (`string`, 任意)
  - `app` (`string`, 任意): `appName` または `bundleID` に対する大文字・小文字無視の部分一致フィルタ
  - `title_regex` (`string`, 任意): `title` に対する正規表現フィルタ
- **戻り値**:
  - `server` (`string`)
  - `frontWindowID` (`number | null`): 許可されたウィンドウのうち最前面のウィンドウ ID。最前面ウィンドウが許可リスト外、DeskMelt 自身が最前面、または非対応サーバの場合は `null`（フィルタ `app`/`title_regex` 適用前の全体リストから判定）。
  - `windows` (`WindowInfo[]`): 各要素は `windowID`, `processID`, `bundleID?`, `appName`, `title`, `frame`（`[[x,y],[w,h]]` ポイント/DIP単位）, `closeButtonOrigin?`, `closeButtonBounds?`, `buttonBackground?`, `displayID?`（ディスプレイ疑似ウィンドウのみ）, `isMinimized?`, `isFrontmost?`。

#### `apps`
`allow.apps` で許可された起動可能アプリ一覧を返す。

- **Annotations**: `readOnlyHint: true`
- **引数**: `server` (`string`, 任意)
- **戻り値**: `{ "server": string, "apps": LaunchableApp[] }`
  - `LaunchableApp`: `{ bundleID, name, isRunning, isInDock }`

#### `launch_app`
`allow.apps` で許可されたアプリを起動し、必要に応じて新しいウィンドウの出現を待つ。

- **Annotations**: `readOnlyHint: false`（`readOnly: false` が必要）
- **引数**:
  - `server` (`string`, 任意)
  - `app` (`string`, **必須**): `allow.apps` に合致する `bundleID` またはアプリ名（完全一致優先、なければ部分一致）。
  - `wait_window` (`boolean`, 任意, 既定 `true`): `true` の場合、最大 10 秒間ウィンドウ出現を待つ（新規ウィンドウを優先し、4 秒経過後は既存ウィンドウへフォールバック）。
- **戻り値**: `{ "server": string, "launched": { "bundleID": string, "windowID"?: number, "window"?: WindowInfo } }`

---

### 6.2 画面取得・比較・録画

#### `screenshot`
許可されたウィンドウまたはディスプレイのロスレス PNG スクリーンショットを取得する（未開通ならストリームを自動で開く）。取得した画像はメモリ内に `shotId` として保存される。

- **Annotations**: `readOnlyHint: true`
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, **必須**)
  - `max_dimension` (`integer`, 任意): 長辺ピクセル上限。省略時は `config.json` の `maxImageDimension`（既定 `1568`）。`0` を指定するとリサイズ無し。
  - `region` (`{ x, y, width, height }`, 任意): 切り抜き領域。**前回このウィンドウで取得したスクリーンショットのピクセル座標系**で指定する（初回時はフル解像度画像基準）。縮小や切り抜きを既に行った画像に対して再切り抜きしたい場合、その画像内のピクセル座標を指定するか、フルサイズを取り直してから指定する。
  - `include_deskmelt` (`boolean`, 任意): **ディスプレイストリーム専用**（`allowDisplays: true` 必須）。`true` で DeskMelt 自身のウィンドウも描画に含める。既定（`false` または省略）では隠される。通常ウィンドウに指定するとエラー。
- **戻り値**:
  - `content[0]` (JSON): `shotId`（`"s1"`, `"s2"`, ...）, `server`, `windowID`, `title`, `imageWidth`, `imageHeight`, `fullWidth`, `fullHeight`, `normRegion` (`{ x, y, width, height }`), `windowSizePoints` (`[w, h]`), およびディスプレイストリーム時は `deskmeltWindowsHidden` (`boolean`)。
  - `content[1]` (Image): `image/png` Base64 データ。

#### `compare`
メモリに保持された 2 つのスクリーンショットをピクセル単位で比較する。2 枚の画像サイズ（`width` × `height`）は一致していなければならない。

- **Annotations**: `readOnlyHint: true`
- **引数**:
  - `shot_a` (`string`, **必須**): 比較元 `shotId`（`"s1"`、`"previous"`、`"latest"` 等）。
  - `shot_b` (`string`, **必須**): 比較先 `shotId`。
  - `region` (`{ x, y, width, height }`, 任意): 画像内ピクセル矩形に限定して比較する。
  - `threshold` (`integer`, 任意, `0..=255`, 既定 `0`): RGBA 各チャンネルの絶対差がこの値以下なら未変化とみなす。
- **戻り値**: `shotA`, `shotB`, `serverA`, `windowIdA`, `serverB`, `windowIdB`, `diff`（`width`, `height`, `regionUsed`, `threshold`, `changed`, `changedPixels`, `totalPixels`, `changedRatio`, `meanAbsDiff`, `maxChannelDiff`, `diffRegion?`, `diffNormRegion?`, `meanRgbA`, `meanRgbB`）。

#### `record`
ストリームから H.264 または HEVC の Annex B 動画パケットを指定秒数ディスクへ録画し、`ffmpeg` によるフレーム抽出／MP4 リマックスコマンドを返す。

- **Annotations**: `readOnlyHint: true`
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, **必須**)
  - `seconds` (`number`, 任意, `0.1..=60.0`, 既定 `3.0`)
  - `include_deskmelt` (`boolean`, 任意): ディスプレイストリーム専用。
  - `output_path` (`string`, 任意): 出力ファイルパス。省略時は一時ディレクトリに `.h264` / `.h265` を生成。
- **戻り値**: `server`, `windowID`, `recording`（`path`, `codec`, `ffmpegFormat`, `bytes`, `durationMs`, `framesTotal`, `framesWritten`, `keyFrames`, `firstKeyAfterMs?`, `conversionFailures`, `truncated`, `ffmpegCommands: { extractFrames, remuxMp4 }`）。

---

### 6.3 UI 要素ツリーとアクセシビリティ操作（プロトコル 20 以降）

#### `snapshot`
ウィンドウの UI 要素ツリーを読み取り、以降の操作で使える `ref`（`e0`, `e1`, ...）をキャッシュする。読み取り専用でウィンドウを前面に出さない。

- **Annotations**: `readOnlyHint: true`
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, **必須**)
  - `max_depth` (`integer >= 0`, 任意): ツリーの最大深さ。
  - `max_nodes` (`integer 1..=2000`, 任意): 取得する最大ノード数。
  - `format` (`"text" | "json"`, 任意, 既定 `"text"`): `"json"` を指定すると整形テキストの `tree` に加えて構造化配列 `nodes` を返す（互換性のため `"tree"` も内部で `"text"` として受理される）。
  - `x`, `y` / `nx`, `ny` (`number`, 任意): 指定した場合、ウィンドウ全体ではなく**その座標直下の最深要素**をルートとしてツリーを取得する（ディスプレイストリーム内部を読む場合の起点にも使う）。
  - `scope` (`"element" | "window"`, 任意, 既定 `"element"`): ディスプレイストリーム上で座標と併用する。`"window"` を指定すると、その座標直下にある**ウィンドウ全体**をルートとして取得する（通常ウィンドウや座標無しでの指定はエラー。macOS メニューバー上の点などウィンドウに属さない点は失敗し、Windows タスクバー上の点はタスクバーウィンドウを返す）。
  - `filter` (`{ role?, nameRegex?, identifier? }`, 任意): 指定条件すべて（AND）に一致するノードと、その祖先ノードのみを残して出力する。`ref` はキャッシュ全体と同一のものが維持される。
    - `role`: 大文字・小文字無視の完全一致。
    - `nameRegex`: `name`, `description`, `value` のいずれかにマッチする正規表現。
    - `identifier`: 大文字・小文字無視の完全一致。
- **戻り値**:
  - `server`, `windowID`, `title`, `at`, `scope`, `pixelBasis`, `generation`, `nodeCount`（フィルタ前総数）, `truncated`, `tree`（Playwright 風インデントテキスト）。
  - `filter` 指定時: `filter`, `matches`, `shownNodes`,（0件かつ `truncated: true` 時は `note`）。
  - `format: "json"` 時: `nodes`（各要素に `ref` + `UIElement` フィールド）。

#### `element_action`
`ref` または `selector` で特定した UI 要素に対して、OS ネイティブのアクセシビリティアクションを実行する。

- **Annotations**: `readOnlyHint: false`（`readOnly: false` が必要、ディスプレイでは `allowDisplayInput: true` も必要）
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, **必須**)
  - `ref` (`string`, 任意) / `selector` (`{ role?, name?, identifier? }`, 任意): **どちらか一方のみ必須**（両方指定・両方省略ともにエラー）。
  - `action` (`string`, **必須**):
    - `"press"`, `"toggle"`, `"expand"`, `"collapse"`, `"select"`, `"focus"`, `"setValue"`, `"increment"`, `"decrement"`, `"scrollIntoView"`
    - （内部パーサは `"showMenu"` および `"set_value"` / `"show_menu"` / `"scroll_into_view"` の表記ゆれも受理する）
  - `value` (`string`, 条件付き必須): `action` が `"setValue"` のとき必須。
  - `screenshot` (`boolean`, 任意, 既定 `false`): `true` の場合、操作後にスクリーンショットを取得して画像も返す。
  - `screenshot_delay_ms` (`integer 0..=5000`, 任意): `screenshot: true` 時に撮影前に待機するミリ秒。
- **戻り値**: `ok`, `windowID`, `generation`, `elementID`, `role`, `name`, `action`, `identifier?`（`screenshot: true` の場合は `screenshot` メタデータの `action` フィールド内に格納され、画像が添付される）。

---

### 6.4 マウス・キーボード・メニュー入力操作

入力系ツール（`click`, `move`, `drag`, `scroll`, `type`, `key`, `press_menu`）はすべて `readOnly: false` を必要とし、ディスプレイストリームに対してはさらに `allowDisplayInput: true` が必要となる。また、以下のツールは `screenshot` と `screenshot_delay_ms` を共通オプションとして持つ（`press_menu` を除く）。

#### `click`
指定したターゲット（座標、`ref`、または `selector`）をクリックする。

- **Annotations**: `readOnlyHint: false`
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, **必須**)
  - ターゲット指定（**次のいずれか 1 種類のみ必須**）:
    - `x`, `y` (`number`): 直前スクリーンショットのピクセル座標
    - `nx`, `ny` (`number`): 正規化座標（`0.0..=1.0`）
    - `ref` (`string`): `snapshot` の `ref`（要素矩形の中心をクリック）
    - `selector` (`{ role?, name?, identifier? }`): 要素矩形の中心をクリック
  - `button` (`"left" | "right" | "other"`, 任意, 既定 `"left"`。`"middle"` も `"other"` として受理)
  - `clicks` (`integer 1..=3`, 任意, 既定 `1`): クリック回数（ダブルクリックは `2`）
  - `modifiers` (`string[]`, 任意): 同時押しする修飾キー（後述）
  - `screenshot` (`boolean`, 任意) / `screenshot_delay_ms` (`integer 0..=5000`, 任意)
- **戻り値**: `ok`, `windowID`, `position` (`{x, y}` 正規化座標), `clicks`, `pixelBasis?`, `hitElement?`（座標指定時）, `warning?`。

#### `move`
ポインタを移動（ホバー）する。引数のターゲット仕様・`modifiers`・`screenshot` は `click` と同一（`button`, `clicks` 無し）。

- **Annotations**: `readOnlyHint: false`
- **戻り値**: `ok`, `windowID`, `position`, `pixelBasis?`, `hitElement?`, `warning?`。

#### `drag`
始点から終点までドラッグする。

- **Annotations**: `readOnlyHint: false`
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, **必須**)
  - 始点: `(from_x, from_y)` または `(from_nx, from_ny)`（必須）
  - 終点: `(to_x, to_y)` または `(to_nx, to_ny)`（必須）
  - `button` (`"left" | "right" | "other"`, 任意, 既定 `"left"`)
  - `steps` (`integer 1..=60`, 任意, 既定 `8`): ドラッグ中間補間ステップ数（ステップ間 8ms 間隔）
  - `modifiers` (`string[]`, 任意)
  - `screenshot` (`boolean`, 任意) / `screenshot_delay_ms` (`integer 0..=5000`, 任意)
- **戻り値**: `ok`, `windowID`, `from`, `to`, `steps`, `pixelBasis?`, `hitElement?`（始点直下の要素）, `warning?`。

#### `scroll`
指定位置（座標省略時はウィンドウ中央 `(0.5, 0.5)`）でスクロールイベントを送信する。

- **Annotations**: `readOnlyHint: false`
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, **必須**)
  - `dx` (`integer`, 任意, 既定 `0`), `dy` (`integer`, 任意, 既定 `0`)
  - `x`, `y` または `nx`, `ny`（任意）
  - `continuous` (`boolean`, 任意, 既定 `false`)
  - `modifiers` (`string[]`, 任意)
  - `screenshot` (`boolean`, 任意) / `screenshot_delay_ms` (`integer 0..=5000`, 任意)
- **戻り値**: `ok`, `windowID`, `position`, `dx`, `dy`, `pixelBasis?`, `warning?`。

#### `type`
Unicode / IME テキストを送信する。

- **Annotations**: `readOnlyHint: false`
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, **必須**)
  - `text` (`string`, **必須**)
  - `screenshot` (`boolean`, 任意) / `screenshot_delay_ms` (`integer 0..=5000`, 任意)
- **戻り値**: `ok`, `windowID`, `typedChars`, `warning?`。
- **備考**: 直前に `cmd+f` 等でフォーカスが移った直後の入力欄では初回入力が無視される場合がある（その場合は `cmd+a` 等を送ってから再度 `type` する）。

#### `key`
キーまたはキーコードの組み合わせ（例: `"cmd+c"`, `"ctrl+shift+p"`, `"enter"`, `"f5"`）を送信する。

- **Annotations**: `readOnlyHint: false`
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, **必須**)
  - `chord` (`string`, **必須**): 構文は付録 7.1 を参照。
  - `screenshot` (`boolean`, 任意) / `screenshot_delay_ms` (`integer 0..=5000`, 任意)
- **戻り値**: `ok`, `windowID`, `chord`, `warning?`。

#### `menu`
対象ウィンドウのメニューバーまたは指定パスのサブメニューを取得する。ディスプレイストリームには使用不可。

- **Annotations**: `readOnlyHint: true`
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, **必須**)
  - `path` (`(string | { index: integer, title: string })[]`, 任意, 既定 `[]`): 空配列でトップレベルメニューバーを取得。文字列指定時は「完全一致 → 大文字小文字無視完全一致 → 末尾の `…` / `...` を除いた正規化一致」の順で照合する。
- **戻り値**: `{ "server": string, "windowID": number, "items": RemoteMenuItem[] }`
  - `RemoteMenuItem`: `{ index, title, isEnabled, isSeparator, isChecked, keyEquivalent, keyModifiers, children? }`
- **プラットフォーム注意**:
  - macOS サーバ: ウィンドウをアクティブ化せずに読み取る。
  - Windows サーバ: トップレベルは非アクティブで取得するが、開いている間だけ子項目を生成する WinUI 系アプリ（メモ帳等）のサブメニューを読む際は、`readOnly: true` であっても対象ウィンドウを前面に出してメニューを一時的に開く。必要なら `key` で `"escape"` を送って閉じる。

#### `press_menu`
指定したメニューパスの項目を実行する。セパレータや無効項目（`isEnabled: false`）は拒否される。ディスプレイストリームには使用不可。

- **Annotations**: `readOnlyHint: false`
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, **必須**)
  - `path` (`(string | { index: integer, title: string })[]`, **必須**, 長さ 1 以上)
- **戻り値**: `{ "server": string, "windowID": number, "pressed": MenuPathElement[] }`

---

### 6.5 待機・クリップボード・通知・ファイル転送・状態/ログ・終了

#### `wait`
各種状態変化・アイドル・画面安定・転送完了を待機する。

- **Annotations**: `readOnlyHint: true`
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, 条件付き必須): `stable_ms`, `element`, `title_regex`, `window_gone` 等で使用。
  - `timeout_ms` (`integer`, 任意, 既定 `10000`): 最大待機時間（ミリ秒）。
  - **待機条件**（以下の優先順位で評価される）:
    1. `stable_ms` (`integer >= 1`): `window_id` 必須。約 100 ms + 往復時間ごとにロスレス PNG を取得し、指定ミリ秒間連続して変化が閾値以下に収まるまで待つ。
       - `stable_ratio` (`number 0..=1`, 既定 `0`): 許容する最大変化ピクセル比率（点滅カーソル対策には `0.001` 程度を指定）。
       - `stable_threshold` (`integer 0..=255`, 既定 `8`): 変化とみなす 1 チャンネル当たりの輝度差閾値。
       - `stable_region` (`{ x, y, width, height }`): 正規化座標（`0..=1`）で監視範囲を限定。
       - 戻り値: `{ server, windowID, wait: { satisfied, waitedMs, frames, stableForMs, lastChangedRatio?, comparisons, changedComparisons, maxChangedRatio, imageSize?, lastDiffRegion?, unionDiffRegion?, unionDiffShape? ("tall_narrow"|"wide_flat"|"compact"|"large"), hint? } }`
    2. `transfer_id` (`integer`): `send_files`（`wait: false`）で返された転送 ID の完了を待つ。他条件は無視される。
    3. `element` (`{ role?, name?, identifier?, gone?: boolean }`): `window_id` 必須。200 ms 間隔で要素ツリーを取得し、該当要素の出現（`gone: false`）または消失（`gone: true`）を待つ。ツリーが `truncated: true` で見つからない場合は自動的に `max_nodes = 2000` に拡張して再試行する。
    4. `title_regex` (`string`): `window_id` のタイトルが正規表現に一致するまで待つ。
    5. `window_gone` (`boolean`): `window_id` が許可ウィンドウ一覧から消えるまで待つ。
    6. `window_appears_app` (`string`) / `window_appears_title_regex` (`string`): 条件に合う許可ウィンドウが出現するまで待つ。
    7. `idle_ms` (`integer`): 指定ウィンドウ（省略時は接続全体）の映像パケット／イベントが無変化のまま指定時間経過するまで待つ。
    8. 条件未指定: `timeout_ms` 分だけ単純スリープする。
- **戻り値（`stable_ms` / `transfer_id` 以外）**: `{ "server": string, "wait": { "satisfied": boolean, "waitedMs": number, "window"?: WindowInfo, "element"?: HitElementInfo, "truncated"?: boolean, "reason"?: string } }`

#### `clipboard`
リモートクリップボードの取得または設定を行う。

- **Annotations**: `readOnlyHint: false`
- **引数**:
  - `server` (`string`, 任意)
  - `action` (`"get" | "set"`, **必須**)
  - `text` (`string`, `set` 時任意): 書き込む UTF-8 テキスト（`public.utf8-plain-text`）。
  - `png_base64` (`string`, `set` 時任意): 書き込む Base64 PNG データ（`public.png`）。`set` 時は `text` と `png_base64` の少なくとも一方が必須で、合計 **8 MiB** 以下。
- **権限**: `"get"` は `readOnly: true` でも実行可能。`"set"` は `readOnly: false` が必要。
- **戻り値**:
  - `"get"` 時: `{ server, hasContent, types?, text?, hasPng? }`（PNG がある場合は `content[1]` に画像添付）。
  - `"set"` 時: `{ server, ok: true, types }`。

#### `notifications`
サーバから転送されて受信した通知（`allow.apps` でフィルタ済み、最大 100 件保持）を一覧表示する。

- **Annotations**: `readOnlyHint: true`
- **引数**: `server` (`string`, 任意)
- **戻り値**: `{ "server": string, "notifications": StoredNotification[] }`（`{ id, appID?, appName, title, body, receivedAtEpochMs }`）

#### `open_notification`
受信した通知をリモートマシン上でクリック／開く（`readOnly: false` かつ `allow.apps` 合致が必須）。

- **Annotations**: `readOnlyHint: false`
- **引数**: `server` (`string`, 任意), `id` (`integer`, **必須**)
- **戻り値**: `{ "server": string, "opened": StoredNotification }`

#### `send_files`
ローカルファイルを指定ウィンドウのドロップ座標（省略時は中央 `(0.5, 0.5)`）へ送信・ドロップする。

- **Annotations**: `readOnlyHint: false`（`readOnly: false`、ディスプレイでは `allowDisplayInput: true` が必要）
- **引数**:
  - `server` (`string`, 任意)
  - `window_id` (`integer`, **必須**)
  - `paths` (`string[]`, **必須**, 1 件以上): ローカルに実在するファイルパス。
  - `x`, `y` または `nx`, `ny`（任意）
  - `wait` (`boolean`, 任意, 既定 `true`): `true` の場合は完了（最大 60 秒）までブロック。`false` の場合は転送開始直後に `transferId` を返す（同名確認ダイアログ等を操作する場合に使い、完了待ちには `wait` ツールで `transfer_id` を渡す。完了まで送信元ファイルを削除しないこと）。
- **戻り値**: `{ "server": string, "position": {x, y}, "pixelBasis"?: ..., "transfer": { transferId, itemCount, totalBytes, doneBytes, finished, outcome } }`

#### `stats`
現在開いているストリームの映像統計（fps, kbps, パケット経過時間, サーバ側エンコード統計）を取得する。

- **Annotations**: `readOnlyHint: true`
- **引数**: `server` (`string`, 任意), `window_id` (`integer`, 任意: 省略時は全オープンストリーム), `recent_packets` (`boolean`, 任意, 既定 `false`): `true` の場合、各ストリームの直近 128 個の映像パケット（`ageMs`, `bytes`, `frameSequence`, `isKeyFrame`、古い順）も返す。
- **戻り値**: `{ "server": string, "streams": WindowStreamStats[] }`

#### `server_logs`
DeskMelt サーバ自身の直近のログ行を取得する。**サーバ設定で `allowServerLogs: true` が必要**（プロトコル 23 以降のサーバが必要）。出力はペアリングコードがマスクされる。

- **Annotations**: `readOnlyHint: true`
- **引数**:
  - `server` (`string`, 任意)
  - `since_seconds` (`number >= 0`, 任意): 現在時刻から指定秒数以内のログに絞る。
  - `max_lines` (`integer 1..=1000`, 任意, サーバ既定 `200`): 新しい順に最大何行返すか（上限 1000 行、1 行 2000 文字、合計 256 KiB。出力は古い順）。
  - `contains` (`string`, 任意): 大文字・小文字を無視した部分一致フィルタ。
  - `timeout_ms` (`integer 1000..=20000`, 任意, 既定 `15000`)
- **戻り値**: `{ "server": string, "lineCount": number, "truncated": boolean, "sinceSeconds"?: number, "contains"?: string, "lines": string[] }`
- **プラットフォーム仕様**: macOS サーバは `OSLogStore` から自プロセスのログを取得するため初回呼び出しに数秒かかることがある。Windows サーバは `server.log` の末尾から読み取る。

#### `request_key_frame`
ウィンドウの映像ストリームに新しいキーフレームを要求し、次のキーフレームが届くまで待つ。届いたパケットは `stats` の `recent_packets` で確認できる。

- **Annotations**: `readOnlyHint: false`, `idempotentHint: true`（ウィンドウの読み取り権限があれば `readOnly: true` でも実行可能）
- **引数**: `server` (`string`, 任意), `window_id` (`integer`, **必須**), `timeout_ms` (`integer 100..=20000`, 任意, 既定 `3000`)
- **戻り値**: `{ "server": string, "windowID": number, "keyFrameArrived": boolean, "latencyMs": number | null }`（`latencyMs` は要求から到着までの時間）

#### `resize_window`
リモートウィンドウのサイズ変更をサーバに要求する（`readOnly: false` が必要。ディスプレイには使用不可）。サーバが別のサイズに落ち着くことがあるため、結果は `windows` で読み直す。

- **Annotations**: `readOnlyHint: false`
- **引数**: `server` (`string`, 任意), `window_id` (`integer`, **必須**), `width` / `height` (`number 1..=16384`, **必須**): ポイント（Windows は DIP）単位
- **戻り値**: `{ "ok": true, "windowID": number, "requestedSize": [number, number], "warning"?: string }`

#### `unlock`
Mac サーバのロック画面にパスワードを入力し、ロックが解除されるまで待つ（`readOnly: false` かつ `allowDestructive: true` が必要。Windows サーバは非対応）。パスワードは結果とエラーではマスクされるが、ツールの引数として AI ツールに渡るため、専用のアカウントで使う。

- **Annotations**: `destructiveHint: true`, `readOnlyHint: false`
- **引数**: `server` (`string`, 任意), `password` (`string`, **必須**), `timeout_ms` (`integer 1000..=30000`, 任意, 既定 `10000`)
- **戻り値**: `{ "server": string, "unlocked": boolean, "sessionState": object | null }`

#### `close_window`
リモートウィンドウを閉じる（`readOnly: false` かつ `allowDestructive: true` が必要。継承子ウィンドウおよびディスプレイには使用不可）。

- **Annotations**: `destructiveHint: true`, `readOnlyHint: false`
- **引数**: `server` (`string`, 任意), `window_id` (`integer`, **必須**)
- **戻り値**: `{ "server": string, "closed": WindowInfo }`

#### `quit_app`
`allow.apps` で許可されたリモートアプリを終了する（`readOnly: false` かつ `allowDestructive: true` が必要）。

- **Annotations**: `destructiveHint: true`, `readOnlyHint: false`
- **引数**: `server` (`string`, 任意), `app` (`string`, **必須**)
- **戻り値**: `{ "server": string, "quit": LaunchableApp }`

#### `release`
1 台またはすべての DeskMelt サーバからクリーンに切断し、リモート側ストリームを解放する。

- **Annotations**: `idempotentHint: true`
- **引数**: `server` (`string`, 任意: 省略時は全サーバ)
- **戻り値**: `{ "released": string[] }`

---

## 7. 付録: キー入力・要素アクション詳細

### 7.1 `key` の `chord` 構文と対応キー一覧

`chord` は `+` で区切った修飾キーと主キーの組み合わせ（例: `"cmd+shift+s"`）で指定する。`+` キー自体を押したい場合は `"+"` または `"cmd++"` のように末尾に `+` を置く（`"plus"` も可）。大文字・小文字は区別されない（ただし単一文字の大文字 `"A"` や `"!"`, `"@"` 等は自動的に Shift 修飾を伴うキーコードとして送信される）。

#### 修飾キー（`modifiers` および `chord` 前置部）

| トークン（大文字・小文字無視） | macOS サーバへの送信 | Windows サーバへの送信 |
|---|---|---|
| `shift`, `⇧` | Shift | Shift |
| `ctrl`, `control`, `ctl`, `⌃` | Control | Control |
| `alt`, `opt`, `option`, `⌥` | Option | Alt |
| `cmd`, `command`, `⌘` | Command | **Control**（Cmd ショートカットを Ctrl へ自動変換） |
| `win`, `super`, `meta`, `gui` | Command | **Windows キー**（右 Command 仮想キー経由） |
| `fn`, `function` | Fn | Fn |

#### 主キー名

- **制御・編集キー**: `return`, `enter`, `kp_enter`, `numpad_enter`, `tab`, `space`, `backspace`, `delete`, `bs`, `forward_delete`, `del`, `forwarddelete`, `esc`, `escape`, `help`, `insert`
- **矢印・ナビゲーション**: `left`, `arrow_left`, `leftarrow`, `right`, `arrow_right`, `rightarrow`, `up`, `arrow_up`, `uparrow`, `down`, `arrow_down`, `downarrow`, `home`, `end`, `pageup`, `page_up`, `pgup`, `pagedown`, `page_down`, `pgdn`
- **日本語 IME キー**: `eisu`, `eisuu`, `kana`
- **記号名エイリアス**: `plus`, `minus`, `comma`, `period`, `dot`, `slash`, `backslash`, `semicolon`, `quote`, `apostrophe`, `grave`, `backtick`, `equal`, `equals`
- **ファンクションキー**: `f1` 〜 `f20`
- **単一文字**: 英数字 `a`–`z` / `A`–`Z` / `0`–`9` および US 配列記号（`!@#$%^&*()_+-=[]{}\\|;:'",.<>/?\`~ `）
