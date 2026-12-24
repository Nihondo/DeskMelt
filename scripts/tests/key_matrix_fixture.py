"""A small copy of the key matrix data for the tests: docs/ref/key-matrix.json is kept in the local (git-ignored) docs,
so the tests must not need it. The rows are real ones (probes, expected keys, a few measured cells)."""
import copy
import json

_DATA = json.loads(r'''
{
  "title": "実キーボード確認表（G-67）",
  "updated": "2026-11-24",
  "about": "縦軸 = 物理キー（JIS PC / JIS Mac の刻印と HID usage）、横軸 = 機種。セルは 3 文字: ①OS に届いたか ②クライアントがワイヤへ何を送ったか ③サーバーの効果。実測は KVM（GL.iNet Comet Q）の実 HID で行い、証拠は docs/tests/comet-hid-phase0-20261124/RESULT.md ほか。表は scripts/key_matrix.py render が生成する（この JSON が正本）。 文字キー（C）の期待は JIS 刻印（ユーザーが JIS キーボードで期待する文字）。",
  "legend": {
    "✔": "KVM（Comet）の実 HID で確認",
    "◎": "物理キーボードで確認（人手）",
    "△": "ソフト注入（SendInput / adb）だけで確認",
    "◇": "代替の HID usage で同じキーコードを再現して確認",
    "✗": "期待と違う",
    "？": "未確認",
    "—": "その機種にそのキーがない・対象外",
    "不": "KVM で送れない（Comet に未定義など）",
    "公": "公開情報ベース（実測なし）"
  },
  "layers": [
    "OS 到達",
    "クライアント送出",
    "サーバー効果"
  ],
  "machines": [
    {
      "id": "ipad",
      "label": "iPad A16"
    },
    {
      "id": "android-tablet",
      "label": "android-tablet Pad 2"
    },
    {
      "id": "android-handheld",
      "label": "android-handheld"
    },
    {
      "id": "windows-pc",
      "label": "windows-pc（Win クライアント）"
    },
    {
      "id": "windows-vm",
      "label": "windows-vm"
    },
    {
      "id": "local-mac",
      "label": "local-mac（Mac クライアント）"
    }
  ],
  "groups": [
    {
      "id": "A",
      "title": "A. IME 系",
      "rows": [
        {
          "id": "hankaku",
          "pc": "半角/全角",
          "mac": "—",
          "hid": "0x35",
          "comet": "Backquote (hankaku)",
          "expect": "Mac サーバー: 入力ソースが日本語⇔ABC で切り替わる。Android は Linux の KEY_GRAVE（41）で届くので、半角/全角（KEY_ZENKAKUHANKAKU 85 = Lang5 0x94）は送れない",
          "cells": {
            "ipad": [
              "✔✔✔",
              "iPad が JIS と判定したあと（変換/無変換を先に送ったあと） [20261124 観測: ABC -> Japanese]"
            ],
            "android-tablet": [
              "✔✔✔",
              "OS には KEY_GRAVE（41）で届く。クライアントが grave か半角/全角かは未確認 [20261124 観測: ABC -> Japanese]"
            ],
            "windows-pc": [
              "✔✔✔",
              "連続で 0xF3↔0xF4 が交互、0.3 秒間隔の 2 回は 1 回分（700 ms の窓） [20261124 観測: ABC -> Japanese]"
            ]
          },
          "probe": {
            "kind": "ime",
            "pre": "eisu",
            "expect": "Japanese"
          },
          "os_expect": {
            "android": [
              "KEY_GRAVE"
            ],
            "windows": [
              "0x29"
            ]
          }
        },
        {
          "id": "henkan",
          "pc": "変換",
          "mac": "—",
          "hid": "0x8A",
          "comet": "Convert (henkan)",
          "expect": "Mac サーバー: かな（日本語）に切り替え",
          "cells": {
            "ipad": [
              "✔✔✔",
              "[20261124 観測: ABC -> Japanese]"
            ],
            "android-tablet": [
              "✔✔✔",
              "ローカル IME を切った状態。ローカル IME 中は Gboard が持つ（リモートへは出ない） [20261124 観測: ABC -> Japanese]"
            ],
            "windows-pc": [
              "✔✔✔",
              "通常の DOWN / UP（scan 0x79、vk 0x1C） [20261124 観測: ABC -> Japanese]"
            ]
          },
          "probe": {
            "kind": "ime",
            "pre": "eisu",
            "expect": "Japanese"
          },
          "os_expect": {
            "android": [
              "KEY_HENKAN"
            ],
            "windows": [
              "0x79"
            ]
          }
        },
        {
          "id": "muhenkan",
          "pc": "無変換",
          "mac": "—",
          "hid": "0x8B",
          "comet": "NonConvert (muhenkan)",
          "expect": "Mac サーバー: 英数（ABC）に切り替え",
          "cells": {
            "ipad": [
              "✔✔✔",
              "[20261124 観測: Japanese -> ABC]"
            ],
            "android-tablet": [
              "✔✔✔",
              "ローカル IME を切った状態 [20261124 観測: Japanese -> ABC]"
            ],
            "windows-pc": [
              "✔✔✔",
              "通常の DOWN / UP（scan 0x7B、vk 0x1D） [20261124 観測: Japanese -> ABC]"
            ]
          },
          "probe": {
            "kind": "ime",
            "pre": "kana",
            "expect": "ABC"
          },
          "os_expect": {
            "android": [
              "KEY_MUHENKAN"
            ],
            "windows": [
              "0x7B"
            ]
          }
        },
        {
          "id": "kana_apple",
          "pc": "—",
          "mac": "かな",
          "hid": "0x90 (Lang1)",
          "comet": "Lang1 (patch-lang-keys.sh)",
          "expect": "Mac サーバー: かな（日本語）に切り替え（kVK_JIS_Kana 0x68 / 0x100）",
          "cells": {
            "ipad": [
              "？？✔",
              "Comet に patch-lang-keys.sh を適用済み（2026-11-24）。iPad の 0x90 → かな の対応を測る [20261124 観測: ABC -> Japanese]"
            ],
            "android-tablet": [
              "✔✔✔",
              "Android は scan 122 → かな（628eec9）。Apple の実機はなくても Comet の Lang1 で測れる [20261124 観測: ABC -> Japanese]"
            ],
            "windows-pc": [
              "✔？✔",
              "scan 0xF2（拡張）、vk 0x16（IME オン）で届く（Windows の IME が オン になる） [20261124 観測: ABC -> Japanese]"
            ],
            "local-mac": [
              "？？？",
              "Mac クライアントのデバッグログ（keys カテゴリの key=）で OS のキーコードを測る"
            ]
          },
          "probe": {
            "kind": "ime",
            "pre": "eisu",
            "expect": "Japanese"
          },
          "os_expect": {
            "android": [
              "KEY_HANGEUL"
            ],
            "windows": [
              "E0:0xF2"
            ]
          }
        }
      ]
    },
    {
      "id": "C",
      "title": "C. 文字キー（記号）。期待 = JIS PC の刻印どおりの文字。iPad / Android は『キーボード配列＝自動』だと US 配列の文字（✗）、『JIS』にすると一致（android-tablet で確認、docs/plan/jis-symbol-keys-20261124.md）。Windows クライアントは自動でも JIS",
      "rows": [
        {
          "id": "minus",
          "pc": "- =",
          "mac": "- =",
          "hid": "0x2D",
          "comet": "Minus",
          "expect": "JIS 刻印: - =（- / =）",
          "cells": {
            "windows-pc": [
              "✔？✔",
              "[20261124 観測: ['-', '=']]"
            ],
            "ipad": [
              "？？✗",
              "キーボード配列＝自動: US 配列の文字（サーバーの ANSI で打たれる）。 『JIS』設定は未確認。 [20261124 観測: ['-', '_']]"
            ],
            "android-tablet": [
              "✔✔✗",
              "キーボード配列＝自動: US 配列の文字（サーバーの ANSI で打たれる）。 『JIS』設定にすると JIS の刻印どおり（✔、2026-11-24）。 [20261124 観測: ['-', '_']]"
            ]
          },
          "probe": {
            "kind": "chars",
            "cases": [
              [
                "Minus",
                "-"
              ],
              [
                "shift+Minus",
                "="
              ]
            ]
          },
          "os_expect": {
            "android": [
              "KEY_MINUS"
            ],
            "windows": [
              "0x0C"
            ]
          }
        },
        {
          "id": "intlro",
          "pc": "ろ ＼",
          "mac": "_ ろ",
          "hid": "0x87",
          "comet": "IntlRo (ro)",
          "expect": "観測のみ。PC の JIS では ろ キーの文字は \\（Shift で _）だが、Mac では kVK_JIS_Underscore の _",
          "cells": {
            "android-tablet": [
              "✔✔？",
              "KEY_RO（89） [20261124 観測: ['', '']]"
            ],
            "windows-pc": [
              "✔？？",
              "[20261124 観測: ['_', '_']]"
            ],
            "ipad": [
              "？？？",
              "[20261124 観測: ['', '']]"
            ]
          },
          "probe": {
            "kind": "chars",
            "cases": [
              [
                "IntlRo",
                null
              ],
              [
                "shift+IntlRo",
                null
              ]
            ]
          },
          "os_expect": {
            "android": [
              "KEY_RO"
            ],
            "windows": [
              "0x73"
            ]
          }
        }
      ]
    },
    {
      "id": "D",
      "title": "D. ナビ・ファンクション",
      "rows": [
        {
          "id": "arrow_right",
          "pc": "→",
          "mac": "→",
          "hid": "0x4F",
          "comet": "ArrowRight (right)",
          "expect": "カーソルが右へ移動",
          "cells": {
            "ipad": [
              "✔✔✔",
              "[20261124 観測: axb]"
            ],
            "android-tablet": [
              "✔✔✔",
              "[20261124 観測: axb]"
            ],
            "windows-pc": [
              "✔？✔",
              "[20261124 観測: axb]"
            ]
          },
          "probe": {
            "kind": "nav",
            "key": "Right"
          },
          "os_expect": {
            "android": [
              "KEY_RIGHT"
            ],
            "windows": [
              "E0:0x4D"
            ]
          }
        },
        {
          "id": "arrow_left",
          "pc": "←",
          "mac": "←",
          "hid": "0x50",
          "comet": "ArrowLeft (left)",
          "expect": "カーソルが左へ移動",
          "cells": {
            "windows-pc": [
              "✔？✔",
              "[20261124 観測: axb]"
            ],
            "ipad": [
              "？？✔",
              "[20261124 観測: axb]"
            ],
            "android-tablet": [
              "✔✔✔",
              "[20261124 観測: axb]"
            ]
          },
          "probe": {
            "kind": "nav",
            "key": "Left"
          },
          "os_expect": {
            "android": [
              "KEY_LEFT"
            ],
            "windows": [
              "E0:0x4B"
            ]
          }
        }
      ]
    },
    {
      "id": "E",
      "title": "E. ショートカット",
      "rows": [
        {
          "id": "cmd_acv",
          "pc": "⌘A / ⌘C / ⌘V",
          "mac": "⌘A / ⌘C / ⌘V",
          "hid": "0xE3 + 0x04/0x06/0x19",
          "comet": "cmd+a / cmd+c / cmd+v",
          "expect": "全選択・コピー・貼り付け（書類の値で確認）",
          "cells": {
            "ipad": [
              "✔✔✔",
              "[20261124 観測: 7878]"
            ],
            "android-tablet": [
              "✔✔✔",
              "アプリのキー割り当てが空であること [20261124 観測: 7878]"
            ],
            "windows-pc": [
              "✔？✔",
              "Ctrl+A / C / V（Ctrl が ⌘ になる） [20261124 観測: 7878]"
            ]
          },
          "probe": {
            "kind": "shortcut",
            "name": "copy_paste"
          },
          "os_expect": {
            "android": [
              "KEY_LEFTMETA",
              "KEY_A"
            ],
            "windows": [
              "0x1D",
              "0x1E"
            ]
          }
        }
      ]
    }
  ]
}
''')


def _row(id, pc, comet, expect, probe, os_expect):
    return {"id": id, "pc": pc, "mac": pc, "hid": "0x00", "comet": comet, "expect": expect, "probe": probe, "os_expect": os_expect}


# Rows added with K0 (2026-11-26): modifier keys, F keys and the input source shortcut, judged from the key probe's own record.
_F = [f"F{n}" for n in range(1, 13)]
_EXTRA = {
    "B": [
        _row("shift", "Shift（左）", "ShiftLeft (shift)", "文字が大文字・記号の上段になる",
             {"kind": "modifier", "chord": "shift+a", "expect_mods": ["shift"]}, {"android": ["KEY_LEFTSHIFT", "KEY_A"], "windows": ["0x2A", "0x1E"]}),
        _row("ctrl", "Ctrl（左）", "ControlLeft (ctrl)", "Mac サーバーへは ⌃（Windows クライアントでは ⌘ になる）",
             {"kind": "modifier", "chord": "ctrl+a", "expect_mods": ["ctrl"], "expect_mods_winclient": ["meta"], "expect_mods_win": None},
             {"android": ["KEY_LEFTCTRL", "KEY_A"], "windows": ["0x1D", "0x1E"]}),
        _row("meta", "Win（左）", "MetaLeft (cmd)", "Mac サーバーへは ⌘（Windows クライアントでは ⌃ になる）",
             {"kind": "modifier", "chord": "cmd+a", "expect_mods": ["meta"], "expect_mods_winclient": ["ctrl"], "expect_mods_win": None},
             {"android": ["KEY_LEFTMETA", "KEY_A"], "windows": ["E0:0x5B", "0x1E"]}),
    ],
    "D": [
        _row("fkeys", "F1〜F12", "F1〜F12", "リモートへ F キーとして届く",
             {"kind": "fkeys", "keys": _F, "codes": [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111], "codes_win": list(range(0x70, 0x7C)), "after_win": {"F10": "F10"}},
             {"android": [f"KEY_F{n}" for n in range(1, 13)],
              "windows": ["0x3B", "0x3C", "0x3D", "0x3E", "0x3F", "0x40", "0x41", "0x42", "0x43", "0x44", "0x57", "0x58"]}),
    ],
    "E": [
        _row("ctrl_space", "Ctrl+Space", "ctrl+Space", "Mac サーバーの入力ソース切り替え（⌃Space）",
             {"kind": "input_source", "chord": "ctrl+Space", "chord_winclient": "cmd+Space", "expect": "Japanese", "expect_win": None},
             {"android": ["KEY_LEFTCTRL", "KEY_SPACE"], "windows": ["E0:0x5B", "0x39"]}),
    ],
}
for _group in _DATA["groups"]:
    _group["rows"].extend(_EXTRA.get(_group["id"], []))
if not any(g["id"] == "B" for g in _DATA["groups"]):
    _DATA["groups"].insert(1, {"id": "B", "title": "B. 修飾キー", "rows": _EXTRA["B"]})


def fixture():
    return copy.deepcopy(_DATA)
