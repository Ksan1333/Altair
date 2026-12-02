//! 声で頼んだ開発の依頼を、確かめてからタスクにする（VOICE-04）。
//!
//! 声の会話では、モデルに「コードを直す頼みだと思ったら、作業にしてよいか 1 文で聞き、最後の行に印を付ける」と頼む。
//! 印は `[[作業|<リポジトリ名>|<題名>|<頼む中身>]]`。Altair は印を抜いて覚え（画面に「頼む・やめる」も出す）、
//! 次に「はい」と言われたら作業を頼み、「いいえ」ならやめる。ほかのことを話したら、提案は捨てる。

use crate::db::Repo;

/// 覚えている提案
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    /// 登録したリポジトリ（名前で選べなかったら None。画面で選んでもらう）
    pub repo_id: Option<String>,
    pub repo_name: String,
    pub title: String,
    pub goal: String,
    pub created_ms: i64,
}

/// 印の中身（`作業|リポジトリ名|題名|中身`）から提案を作る
pub fn parse_marker(marker: &str, repos: &[Repo], now_ms: i64) -> Option<Proposal> {
    let mut parts = marker.splitn(4, '|').map(str::trim);
    if parts.next()? != "作業" {
        return None;
    }
    let repo_name = parts.next().unwrap_or("").to_string();
    let title: String = parts.next().unwrap_or("").chars().take(100).collect();
    let goal = parts.next().unwrap_or("").to_string();
    if title.is_empty() && goal.is_empty() {
        return None;
    }
    let title = if title.is_empty() {
        goal.chars().take(40).collect()
    } else {
        title
    };
    let goal = if goal.is_empty() { title.clone() } else { goal };
    let wanted = repo_name.to_lowercase();
    let repo = repos
        .iter()
        .find(|r| r.name.to_lowercase() == wanted)
        .or(if repos.len() == 1 {
            repos.first()
        } else {
            None
        });
    Some(Proposal {
        repo_id: repo.map(|r| r.id.clone()),
        repo_name: repo.map(|r| r.name.clone()).unwrap_or(repo_name),
        title,
        goal,
        created_ms: now_ms,
    })
}

/// 提案に答えられる長さ（問いかけの直後だけ。2026-12-01 に、10 分前の提案が別の「はい」で作業になった）
pub const PROPOSAL_TTL_MS: i64 = 3 * 60_000;

/// 聞き取った文に出てくるリポジトリ（名前か読み。1 つに決まるときだけ）
pub fn repo_in_text<'a>(text: &str, repos: &'a [Repo]) -> Option<&'a Repo> {
    let t = text.to_lowercase();
    let hits: Vec<&Repo> = repos
        .iter()
        .filter(|r| {
            let name = r.name.to_lowercase();
            t.contains(&name)
                || super::reading::reading_of(&r.name)
                    .is_some_and(|k| text.contains(k) || text.contains(k.trim_end_matches('ウ')))
        })
        .collect();
    (hits.len() == 1).then(|| hits[0])
}

/// 提案と同じ作業（同じリポジトリ・同じ題名）を、もう頼んであるか（1 時間以内で、失敗・捨てたものは除く）
pub fn already_requested(p: &Proposal, tasks: &[crate::db::Task], now_ms: i64) -> bool {
    tasks.iter().any(|t| {
        t.repo_id.is_some()
            && t.repo_id == p.repo_id
            && t.title == p.title
            && now_ms - t.created_ms < 3_600_000
            && !matches!(t.status.as_str(), "failed" | "discarded")
    })
}

/// 提案への答え
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// 答えではない（ほかの話）
    Other,
}

/// 聞き取った文が「はい」「いいえ」か。長い文は答えとみなさない
pub fn answer_of(text: &str) -> Answer {
    let t: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && !"、。，．,.!！?？…ー〜".contains(*c))
        .collect();
    if t.is_empty() || t.chars().count() > 20 {
        return Answer::Other;
    }
    // 「いいえ」は「いい」を含むので、断りを先に見る
    const NO: [&str; 10] = [
        "いいえ",
        "いや",
        "やめ",
        "キャンセル",
        "いらない",
        "要らない",
        "待って",
        "まって",
        "だめ",
        "ダメ",
    ];
    const YES: [&str; 13] = [
        "はい",
        "うん",
        "お願い",
        "おねがい",
        "頼む",
        "頼んで",
        "たのむ",
        "いいよ",
        "いいです",
        "オッケー",
        "よろしく",
        "やって",
        "進めて",
    ];
    if NO.iter().any(|w| t.contains(w)) {
        return Answer::No;
    }
    if YES.iter().any(|w| t.contains(w)) || t.eq_ignore_ascii_case("ok") {
        return Answer::Yes;
    }
    Answer::Other
}

/// 声の会話でモデルに足す指示。リポジトリは名前だけを渡す（中身は送らない）
pub fn voice_system(repos: &[Repo]) -> String {
    let names: Vec<&str> = repos
        .iter()
        .filter(|r| r.destination != "local")
        .map(|r| r.name.as_str())
        .collect();
    let list = if names.is_empty() {
        "（登録はありません）".to_string()
    } else {
        names.join("、")
    };
    format!(
        "これは声の会話です。返事は読み上げるので、2〜3 文の話し言葉にし、表・箇条書き・コード・URL は使いません。\n\
         持ち主の答えが欲しいとき（聞き取れなかった・場所や条件が分からない・どれにするか選んでほしいなど）は、\
         返事の最後を必ず「〜ですか？」「〜を教えてもらえますか？」のような問いかけの文で終えます（そのときだけ、Altair が続けて声を聞きます）。\
         答えが要らないときは問いかけで終えません。\n\
         持ち主がコードを直す・足す・調べるなど、リポジトリでの作業を頼んだと思ったら、作業にしてよいかを 1 文で聞き、\
         返事の最後の行に [[作業|リポジトリ名|題名|頼む中身]] を付けます（題名は 20 文字まで、頼む中身は分かったことを具体的に）。\
         リポジトリ名は次から選び、分からなければ空にします：{list}
\n         持ち主の言葉は声を文字にしたものなので、リポジトリ名がひらがな・カタカナ・似た音の漢字（例：Basho が「場所」「芭蕉」、\n         Kiln が「キルン」）で書かれていることがあります。上の名前と音が近ければ、そのリポジトリのことだとみなし、\n         返事では正しい名前で呼びます。どちらか迷うときは、名前を挙げて確かめます。\n\
         声の聞き取りは言葉を取り違えることがあります（例：「テンキー」が「天気」、「キーボード」が「キーボード」以外の字）。\
         前後の話と合わないときは、音の近い言葉に読み替えて答えます。\n\
         英語・英字の名前（製品名・会社名など）を書くときは、すぐ後ろに《カタカナの読み》を付けます（例：Keychron《キークロン》 K2、HHKB《エイチエイチケービー》）。\
         読み上げではこの読みを使い、画面では読みを隠します。"
    )
}

/// 返事の最後の文が問いかけか（答えを待っているか）。問いかけで終わったときだけ、続けて聞く
/// （2026-12-01 に「明らかに会話が終わったのに、まだ声を聞こうとする」と言われた）
pub fn asks_back(reply: &str) -> bool {
    let t = reply
        .trim()
        .trim_end_matches(['。', '.', '！', '!', '」', ' ', '\n']);
    if t.ends_with(['？', '?']) {
        return true;
    }
    // 最後の文だけを見る
    let last = t
        .rsplit(['。', '！', '!', '？', '?', '\n'])
        .next()
        .unwrap_or(t)
        .trim();
    const ENDS: &[&str] = &[
        "か",
        "かな",
        "かね",
        "教えてください",
        "教えて",
        "決めてください",
        "選んでください",
        "言ってください",
        "どうしますか",
        "どうする",
    ];
    if ENDS.iter().any(|e| last.ends_with(e)) {
        return true;
    }
    // 問いかけの形でなくても、最後の文で答えを頼んでいれば聞く（2026-12-01：「場所を教えてもらえれば調べ直します。」
    // 「もう一度県名を教えてもらえればすぐ調べます。」のあとに聞かず、持ち主が呼び直していた）
    const ASKS: &[&str] = &[
        "教えてもら",
        "教えていただ",
        "教えてくだ",
        "聞かせて",
        "言ってもら",
        "選んでもら",
        "決めてもら",
        "知らせてくだ",
        "でしょうか",
    ];
    ASKS.iter().any(|e| last.contains(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 名前か読みでリポジトリを選び_同じ作業は二度頼まない() {
        let repos = [repo("r1", "Basho"), repo("r2", "AgentRules")];
        assert_eq!(
            repo_in_text("バショウのほう", &repos).map(|r| r.id.as_str()),
            Some("r1")
        );
        assert_eq!(
            repo_in_text("basho で", &repos).map(|r| r.id.as_str()),
            Some("r1")
        );
        assert_eq!(repo_in_text("はい", &repos), None);
        let p = Proposal {
            repo_id: Some("r1".into()),
            repo_name: "Basho".into(),
            title: "README末尾に署名追加".into(),
            goal: String::new(),
            created_ms: 0,
        };
        let t = crate::db::Task {
            repo_id: Some("r1".into()),
            title: "README末尾に署名追加".into(),
            status: "running".into(),
            created_ms: 1_000,
            ..Default::default()
        };
        assert!(already_requested(&p, std::slice::from_ref(&t), 60_000));
        assert!(!already_requested(
            &p,
            &[crate::db::Task {
                status: "failed".into(),
                ..t.clone()
            }],
            60_000
        ));
        assert!(!already_requested(
            &p,
            std::slice::from_ref(&t),
            2 * 3_600_000
        ));
    }

    #[test]
    fn 問いかけで終わった返事だけ続けて聞く() {
        assert!(asks_back(
            "README に一文を足すんですね。作業として頼んでいいですか？"
        ));
        assert!(asks_back("どのファイルを直しますか。"));
        assert!(asks_back("何を書き足したいか教えてください。"));
        assert!(!asks_back("気にしないでください。また、いつでもどうぞ。"));
        assert!(!asks_back("明日の東京は晴れです。"));
        assert!(asks_back(
            "東京だと思って調べました。東京以外でしたら、場所を教えてもらえれば調べ直します。"
        ));
        assert!(asks_back(
            "千葉県か長野県あたりでしょうか、もう一度県名を教えてもらえればすぐ調べます。"
        ));
        assert!(!asks_back("分かりました。やめておきます。"));
        // 途中に問いがあっても、最後が問いでなければ聞かない
        assert!(!asks_back("どうしますか？　では、作業を頼みました。"));
    }

    fn repo(id: &str, name: &str) -> Repo {
        Repo {
            id: id.into(),
            name: name.into(),
            path: String::new(),
            default_branch: "main".into(),
            check_command: String::new(),
            allow_commands: vec![],
            push_mode: "review".into(),
            destination: "open".into(),
            show_diff: true,
            needs_release: false,
            server_paths: vec![],
            created_ms: 0,
            updated_ms: 0,
        }
    }

    #[test]
    fn 印から提案を作り_名前でリポジトリを選ぶ() {
        let repos = [repo("r1", "sample-app"), repo("r2", "sample-web")];
        let p = parse_marker(
            "作業|Sample-Web|説明書を短く|README の手順を 3 行にする",
            &repos,
            5,
        )
        .unwrap();
        assert_eq!(
            (
                p.repo_id.as_deref(),
                p.title.as_str(),
                p.goal.as_str(),
                p.created_ms
            ),
            (Some("r2"), "説明書を短く", "README の手順を 3 行にする", 5)
        );
        let p = parse_marker("作業||直す|", &repos, 0).unwrap();
        assert_eq!(
            (p.repo_id, p.goal.as_str()),
            (None, "直す"),
            "名前がなく 2 つあれば選ばない"
        );
        assert_eq!(
            parse_marker("作業||直す|", &repos[..1], 0)
                .unwrap()
                .repo_id
                .as_deref(),
            Some("r1"),
            "1 つだけならそれ"
        );
        assert!(parse_marker("ほか|a|b|c", &repos, 0).is_none());
        assert!(parse_marker("作業|a||", &repos, 0).is_none());
    }

    #[test]
    fn はいといいえを聞き分ける() {
        for t in [
            "はい",
            "はい、お願いします。",
            "うん",
            "頼んで",
            "OK",
            "よろしく！",
        ] {
            assert_eq!(answer_of(t), Answer::Yes, "{t}");
        }
        for t in [
            "いいえ",
            "いや、やめておく",
            "キャンセルで",
            "ちょっと待って",
        ] {
            assert_eq!(answer_of(t), Answer::No, "{t}");
        }
        for t in [
            "",
            "明日の天気は？",
            "はいはい、それより今日の支出をまとめて読み上げてほしいんだけど",
        ] {
            assert_eq!(answer_of(t), Answer::Other, "{t}");
        }
    }

    #[test]
    fn 声の指示にはローカルだけのリポジトリの名前を入れない() {
        let mut secret = repo("r3", "work-site");
        secret.destination = "local".into();
        let s = voice_system(&[repo("r1", "sample-app"), secret]);
        assert!(s.contains("sample-app") && !s.contains("work-site"));
        assert!(voice_system(&[]).contains("登録はありません"));
        // 聞き違えた名前（「場所」→ Basho）も、音が近ければ同じリポジトリとみなすよう伝える
        assert!(s.contains("音が近ければ"));
    }
}
