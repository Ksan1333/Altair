//! 許可を求めるときに見せる、行ごとの差分（unified 形式に近いもの）。
//!
//! 行頭が "+ " は足す行、"- " は消す行、"  " は前後の変わらない行、"@@" は場所。

/// 前後に見せる変わらない行の数
const CONTEXT: usize = 3;
/// 差分の上限（行）。超えたら後ろを省く
const MAX_LINES: usize = 300;
/// これを超える大きさ（行数の積）は、きちんと比べずに全部消して全部足したことにする
const MAX_CELLS: usize = 4_000_000;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Same,
    Del,
    Add,
}

fn lines(text: &str) -> Vec<&str> {
    text.lines().collect()
}

/// 最長共通部分列で、行ごとの操作の並びを作る
fn ops(a: &[&str], b: &[&str]) -> Vec<(Op, usize, usize)> {
    // 前後の同じ行は先に除く（よくある小さな変更を速くする）
    let mut pre = 0;
    while pre < a.len() && pre < b.len() && a[pre] == b[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < a.len() - pre && suf < b.len() - pre && a[a.len() - 1 - suf] == b[b.len() - 1 - suf] {
        suf += 1;
    }
    let (am, bm) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    let mut out: Vec<(Op, usize, usize)> = (0..pre).map(|i| (Op::Same, i, i)).collect();
    if am.len().saturating_mul(bm.len()) > MAX_CELLS {
        out.extend((0..am.len()).map(|i| (Op::Del, pre + i, 0)));
        out.extend((0..bm.len()).map(|j| (Op::Add, 0, pre + j)));
    } else {
        let (n, m) = (am.len(), bm.len());
        let mut dp = vec![0u32; (n + 1) * (m + 1)];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                dp[i * (m + 1) + j] = if am[i] == bm[j] {
                    dp[(i + 1) * (m + 1) + j + 1] + 1
                } else {
                    dp[(i + 1) * (m + 1) + j].max(dp[i * (m + 1) + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && am[i] == bm[j] {
                out.push((Op::Same, pre + i, pre + j));
                i += 1;
                j += 1;
            } else if j < m && (i == n || dp[i * (m + 1) + j + 1] > dp[(i + 1) * (m + 1) + j]) {
                out.push((Op::Add, 0, pre + j));
                j += 1;
            } else {
                out.push((Op::Del, pre + i, 0));
                i += 1;
            }
        }
    }
    let (ae, be) = (a.len() - suf, b.len() - suf);
    out.extend((0..suf).map(|k| (Op::Same, ae + k, be + k)));
    out
}

/// 差分の文字。変更がなければ「（変更なし）」
pub fn unified(old: &str, new: &str) -> String {
    let a = lines(old);
    let b = lines(new);
    let all = ops(&a, &b);
    if all.iter().all(|(op, _, _)| *op == Op::Same) {
        return "（変更なし）".into();
    }
    // 変更のある行の前後 CONTEXT 行だけを見せる
    let changed: Vec<usize> = all.iter().enumerate().filter(|(_, (op, _, _))| *op != Op::Same).map(|(k, _)| k).collect();
    let mut show = vec![false; all.len()];
    for &k in &changed {
        let from = k.saturating_sub(CONTEXT);
        let to = (k + CONTEXT).min(all.len() - 1);
        for s in show.iter_mut().take(to + 1).skip(from) {
            *s = true;
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut prev_shown = false;
    for (k, (op, i, j)) in all.iter().enumerate() {
        if !show[k] {
            prev_shown = false;
            continue;
        }
        if !prev_shown {
            // 塊の始まりに、新しいファイルでの行番号を書く
            let line = match op {
                Op::Del => all[..k].iter().filter(|(o, _, _)| *o != Op::Del).count() + 1,
                _ => *j + 1,
            };
            out.push(format!("@@ {line} 行目 @@"));
        }
        prev_shown = true;
        out.push(match op {
            Op::Same => format!("  {}", a[*i]),
            Op::Del => format!("- {}", a[*i]),
            Op::Add => format!("+ {}", b[*j]),
        });
        if out.len() >= MAX_LINES {
            out.push(format!("…（差分が長いので {MAX_LINES} 行で省略）"));
            break;
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 変えた行と前後だけを見せる() {
        let old = (1..=20).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
        let new = old.replace("\n10\n", "\n十\n");
        let d = unified(&old, &new);
        assert_eq!(d, "@@ 7 行目 @@\n  7\n  8\n  9\n- 10\n+ 十\n  11\n  12\n  13");
    }

    #[test]
    fn 新しいファイルはすべて足す行() {
        assert_eq!(unified("", "a\nb"), "@@ 1 行目 @@\n+ a\n+ b");
    }

    #[test]
    fn 離れた変更は塊を分ける() {
        let old = (1..=30).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
        let new = old.replace("\n2\n", "\n二\n").replace("\n28\n", "\n二十八\n");
        let d = unified(&old, &new);
        assert_eq!(d.matches("@@").count(), 4, "{d}");
        assert!(d.contains("+ 二\n") && d.contains("+ 二十八"));
    }

    #[test]
    fn 変更がなければそう書く() {
        assert_eq!(unified("a\nb", "a\nb"), "（変更なし）");
    }

    #[test]
    fn 行を足すだけ() {
        assert_eq!(unified("a\nc", "a\nb\nc"), "@@ 1 行目 @@\n  a\n+ b\n  c");
    }
}
