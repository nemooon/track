#!/usr/bin/env python3
# Stand-in for the AI on the made-up data of seed-demo.py (the same words as the pictures of PR #87).
import json, os, sys
t = sys.stdin.read()
if "出力テンプレート" in t:
    print(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "weekly.md"), encoding="utf-8").read())
elif "フォーム" in t:
    print(json.dumps({"title": "お問い合わせフォームの入力チェック", "memo": ["必須項目とメールアドレスの形式を確認", "送信前にエラーを項目の下へ表示"]}, ensure_ascii=False))
else:
    print(json.dumps({"title": "帳票の印刷プレビューの崩れを修正", "memo": ["改ページの位置を直した", "表示を確認"]}, ensure_ascii=False))
