# プライバシーポリシー

[English](PRIVACY.md)

このポリシーは、Mac・Windows・iPad・iPhone・Android 用の DeskMelt と、Mac・Windows 用の DeskMelt Server に適用されます。DeskMelt の開発者は [Nihondo](https://github.com/Nihondo) です。

最終更新日: 2026 年 12 月 30 日

## 要点

DeskMelt にはアカウントも広告もなく、独自の利用統計も集めません。接続中の内容、コンピュータの名前、ペアリングコードが開発者に届くことはありません。

## DeskMelt が扱うもの

DeskMelt は、自分のコンピュータのウィンドウを、自分の別の機器に表示します。そのために、2 台の間で次のものをやり取りします。

- ウィンドウの映像と音声、ウィンドウとアプリの名前
- キー入力、ポインタの動き、タッチ操作
- クリップボード、通知、ファイル（それぞれの機能を使うとき）
- Windows PC のユーザー アカウント制御の確認の画面と、それへの応答（PC で管理者のウィンドウの操作をオンにし、端末で許可したとき）

これらは、自分の Tailscale ネットワークを通り、機器の間で直接、または Tailscale の中継サーバを経由して送られます。Tailscale が機器から機器まで暗号化するので、開発者にも Tailscale にも内容は読めません。

## 端末に残るもの

- 追加したサーバの名前とアドレス、アプリの設定
- ペアリングコード（OS の資格情報の保管場所: キーチェーン、Android Keystore、Windows 資格情報マネージャー）
- 受け取ったファイルと、送ったファイルや画像の一時的なコピー
- 管理者のウィンドウの操作がオンかどうか（Windows PC）。オンにするときに、Windows Hello または Windows のパスワードの入力を求めます。確認するのは Windows で、DeskMelt はパスワードを保存せず、どこにも送りません。
- 問題を調べるためのログ。DeskMelt がログを送信することはありません。報告に添付するかどうかは自分で決められます。

カメラ（iPad・iPhone・Android）は、ペアリング用の QR コードの読み取りだけに使います。画像は端末の中で処理し、保存しません。

## 保存と削除

データは、自分で削除するまで自分の機器に残ります。**設定… › サーバ** の **登録を削除** で、サーバとそのペアリングコードを消せます。Android では、アプリをアンインストールすると、アプリ専用の領域に保存したものもすべて消えます。ほかの OS では、保存したペアリングコードが OS に残ることがあるので、アンインストールする前にサーバの登録を削除してください。

開発者は接続中のデータを持っていないため、開示や削除の対象になるデータはありません。

## そのほかの通信

- **アップデート**（Mac・Windows）: 1 日 1 回、`products.desireforwealth.com` に新しいバージョンがあるかを問い合わせます。通常の Web アクセスと同じく、IP アドレスとアプリの名前・バージョンがこのサイトに伝わります。更新に同意すると、ファイルは GitHub からダウンロードされます。毎日の確認を止めるには、**設定… › アップデート** の **アップデートを自動的に確認** をオフにします。
- **アプリストア**: ストアから DeskMelt を入れると、インストール数、クラッシュの記録、評価とレビューなどの情報が、ストアから開発者に提供されます。TestFlight では、インストールした日、使用回数、送信したフィードバックも含まれ、メールで招待された場合は名前とメールアドレスも含まれます。[TestFlight とプライバシー](https://www.apple.com/legal/privacy/data/ja/test-flight/) と [Google のプライバシーポリシー](https://policies.google.com/privacy?hl=ja) を参照してください。
- **QR コード**（GitHub で配布した Android の APK、バージョン 0.9.1 まで）: ペアリング用の QR コードの読み取りに Google ML Kit を使います。カメラの画像は端末の外に出ませんが、端末とアプリの情報や動作状況が ML Kit から Google に送られます（[ML Kit の規約とプライバシー](https://developers.google.com/ml-kit/terms)）。それより後のビルドでは ML Kit を使いません。

[Tailscale](https://tailscale.com/privacy-policy) と [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement) には、それぞれのポリシーがあります。

## 子どもの利用

DeskMelt は、自分のコンピュータを管理する人のためのツールです。子どもに向けたものではありません。

## 問い合わせ

このポリシーについての質問は、[GitHub Issues](https://github.com/Nihondo/DeskMelt/issues) に投稿してください。投稿は公開されるので、個人情報は書かないでください。非公開で連絡したいときは、アプリのストアのページにある開発者のメールアドレスを使ってください。

## 変更

変更はこのページで公開します。以前の内容はすべて[変更履歴](https://github.com/Nihondo/DeskMelt/commits/main/PRIVACY_ja.md)で確認できます。
