"""Fills an empty demo home with made-up clients, projects, tags and entries, for the README's
screenshots: this week's Monday to Thursday by hand (last week's until Friday comes), the 81 weeks before
it made up with a fixed random seed so the report's heatmap is filled, and two made-up Claude Code
conversations on that Thursday afternoon, which the calendar offers as candidates. No real data.

    cargo build --workspace
    python3 scripts/seed-demo.py /tmp/demohome
    HOME=/tmp/demohome TRACK_DATA_DIR=/tmp/demohome/.track-gpui TRACK_GPUI_WINDOW=1440x900 \
      TRACK_GPUI_APPEARANCE=light ./target/debug/track-gpui        # then scripts/winshot.sh
The candidates are named by the AI of the settings (Apple Intelligence on a Mac that has it); without one
they show the conversations' own titles.
For the report, go back 40 weeks (the \"<\" button; the script prints that week): at 1440 wide the heatmap
has 82 weeks, and from there all of them are filled.
"""
import datetime, json, os, subprocess, sys, uuid
D = os.path.abspath(sys.argv[1])
TODAY = datetime.date.today()
MONDAY = TODAY - datetime.timedelta(days=TODAY.weekday())
if TODAY.weekday() < 4:
    MONDAY -= datetime.timedelta(days=7)
CLI = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "target", "debug", "track-cli")
env = dict(os.environ, HOME=D, TRACK_DATA_DIR=D + "/.track-gpui")
def cli(*a):
    r = subprocess.run([CLI, *a], env=env, capture_output=True, text=True)
    out = json.loads(r.stdout)
    if not out.get("ok", True):
        raise SystemExit(f"{a}: {out}")
    return out
def find_id(o):
    if isinstance(o, dict):
        for k in ("id",):
            if k in o and isinstance(o[k], str): return o[k]
        for v in o.values():
            r = find_id(v)
            if r: return r
    if isinstance(o, list):
        for v in o:
            r = find_id(v)
            if r: return r
tags = {n: find_id(cli("tag", "create", "--name", n, "--color", c)) for n, c in [("打合せ", "#8b5cf6"), ("開発", "#0ea5e9"), ("デザイン", "#f97316"), ("事務", "#64748b")]}
clients = {n: find_id(cli("client", "create", "--name", n, "--confirmed")) for n in ["アオバ製作所", "ミナト商事", "社内"]}
projects = {}
for key, client, name, color in [
    ("web", "アオバ製作所", "コーポレートサイト改修", "#2563eb"),
    ("sys", "ミナト商事", "受発注システム保守", "#16a34a"),
    ("rec", "ミナト商事", "採用サイト", "#ea580c"),
    ("in", "社内", "定例・事務", "#7c3aed"),
]:
    projects[key] = find_id(cli("project", "create", "--client-id", clients[client], "--name", name, "--color", color, "--confirmed"))
E = [
    # (day of November 2026, moved to the week shown; start, end, project, title, tag)
    (16, "10:00", "10:30", "in", "朝会", "打合せ"),
    (16, "10:30", "12:30", "web", "トップページのワイヤー作成", "デザイン"),
    (16, "13:30", "15:00", "web", "お知らせ一覧のコーディング", "開発"),
    (16, "15:00", "16:00", "sys", "問い合わせ対応", None),
    (16, "16:00", "18:00", "sys", "発注 CSV の取込み修正", "開発"),
    (17, "10:00", "10:30", "in", "朝会", "打合せ"),
    (17, "10:30", "12:00", "rec", "採用サイトの構成案", "デザイン"),
    (17, "13:00", "14:00", "rec", "採用担当者と打合せ", "打合せ"),
    (17, "14:00", "17:30", "web", "お知らせ一覧のコーディング", "開発"),
    (17, "17:30", "18:30", "in", "経費精算", "事務"),
    (18, "10:00", "10:30", "in", "朝会", "打合せ"),
    (18, "10:30", "13:00", "sys", "在庫画面の検索を速くする", "開発"),
    (18, "14:00", "15:00", "web", "デザインレビュー", "打合せ"),
    (18, "15:00", "18:30", "rec", "募集要項ページのデザイン", "デザイン"),
    (19, "10:00", "10:30", "in", "朝会", "打合せ"),
    (19, "10:30", "12:30", "sys", "在庫画面の検索を速くする", "開発"),
    # Thursday afternoon is left to the conversations below.
]
def on(day, time):
    return f"{MONDAY + datetime.timedelta(days=day - 16)}T{time}:00+09:00"
# (day, start, end, folder, title, what was said, project and title of the entry already registered from it)
TALKS = [
    (16, "13:30", "15:00", "corporate-site", "お知らせ一覧のコーディング", "お知らせ一覧のページを作って", ("web", "お知らせ一覧のコーディング")),
    (16, "16:00", "18:00", "order-system", "発注 CSV の取込み修正", "発注 CSV の取込みで落ちる行を直して", ("sys", "発注 CSV の取込み修正")),
    (19, "13:30", "15:30", "corporate-site", "お問い合わせフォームの入力チェック", "お問い合わせフォームに入力チェックを付けて", None),
    (19, "16:00", "17:30", "order-system", "帳票の印刷プレビューの崩れを直す", "帳票の印刷プレビューが崩れるので直して", None),
]
registered = {}
for day, s, e, folder, title, said, entry in TALKS:
    session = str(uuid.uuid5(uuid.NAMESPACE_URL, title))
    if entry:
        registered[(day, *entry)] = session
    at, end = (datetime.datetime.fromisoformat(on(day, t)) for t in (s, e))
    lines = [{"type": "custom-title", "customTitle": title, "sessionId": session}]
    replies = [said, "分かりました。今の作りを確かめます。", "その形で進めて", "直しました。テストも通っています。", "表示も確かめて", "確かめました。崩れていません。"]
    i = 0
    while at <= end:
        role = ("user", "assistant")[i % 2]
        lines.append({"type": role, "sessionId": session, "cwd": f"/Users/demo/{folder}", "timestamp": at.astimezone(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.000Z"),
                      "message": {"role": role, "content": replies[i % len(replies)]}})
        at, i = at + datetime.timedelta(minutes=10), i + 1
    d = os.path.join(D, ".claude", "projects", f"-Users-demo-{folder}")
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, session + ".jsonl"), "w") as f:
        f.writelines(json.dumps(line, ensure_ascii=False) + "\n" for line in lines)
for day, s, e, p, title, tag in E:
    args = ["create", "--start", on(day, s), "--end", on(day, e), "--title", title, "--project-id", projects[p], "--confirmed"]
    if session := registered.get((day, p, title)):
        args += ["--source", "claude", "--session-id", session, "--request-id", str(uuid.uuid4())]
    if tag: args += ["--tag-id", tags[tag]]
    cli(*args)
# Made-up weekdays before that week, so the heatmap is filled. One project leads for a few weeks at
# a time, as work does.
import random
rng = random.Random(7)
TITLES = {
    "web": [("ページのコーディング", "開発"), ("デザインレビュー", "打合せ"), ("画像の書き出し", "デザイン")],
    "sys": [("問い合わせ対応", None), ("不具合の調査", "開発"), ("帳票の修正", "開発")],
    "rec": [("ページのデザイン", "デザイン"), ("原稿の確認", "打合せ")],
    "in": [("社内定例", "打合せ"), ("経費精算", "事務")],
}
FIRST = MONDAY - datetime.timedelta(weeks=81)
LEADS = ["web", "sys", "rec", "web", "in", "sys"]
day = FIRST
while day < MONDAY:
    weekend = day.weekday() >= 5
    if weekend:
        minutes = rng.choice([60, 90, 120]) if rng.random() < 0.06 else 0
    else:
        minutes = rng.choices([0, 90, 210, 300, 420, 480], [6, 6, 12, 20, 30, 26])[0]
    t = 10 * 60
    while minutes > 0:
        length = min(minutes, rng.choice([60, 90, 120, 150]))
        lead = LEADS[(day - FIRST).days // 7 // 5 % len(LEADS)]
        p = lead if rng.random() < 0.6 else rng.choices(["web", "sys", "rec", "in"], [4, 4, 2, 1])[0]
        title, tag = rng.choice(TITLES[p])
        if t == 12 * 60:
            t += 60  # lunch
        s, e = t, t + length
        args = ["create", "--start", f"{day}T{s // 60:02}:{s % 60:02}:00+09:00", "--end", f"{day}T{e // 60:02}:{e % 60:02}:00+09:00", "--title", title, "--project-id", projects[p], "--confirmed"]
        if tag: args += ["--tag-id", tags[tag]]
        cli(*args)
        t, minutes = e, minutes - length
    day += datetime.timedelta(days=1)
print(cli("status"))
shown = MONDAY - datetime.timedelta(weeks=40, days=1)
print(f"レポートの画像は {shown:%-m月%-d日} からの週で撮る")
