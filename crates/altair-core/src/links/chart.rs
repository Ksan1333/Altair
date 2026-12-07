//! 会話の道具 chart：渡された数字から、Chart.js のグラフのアーティファクト（HTML）を Altair が作る（2026-12-07 ユーザーの希望
//! 「自作アプリ系から入れた情報をもとに会話のツールとしてグラフを書いたりできるようにしてほしい」）。
//!
//! モデルにはグラフのコードを書かせず、題名・種類・ラベル・系列（数字）だけを渡させる。HTML は決まった形で作り、
//! 数字は JSON として埋め込む（`</` は書き換える）。見せるのは今のアーティファクトの窓（sandbox・通信なし）と同じ。

use serde_json::{Value, json};

pub const NAME: &str = "chart";
const MAX_POINTS: usize = 400;
const MAX_SERIES: usize = 8;

pub fn spec() -> Value {
    json!({ "type": "function", "function": {
        "name": NAME,
        "description": "数字をグラフにして会話に置く（Kurashi の体重・ReviewInsight の作業時間・支出などを、ほかの道具で読んだあとに使う）。返ってきた artifact の印を、返事の文にそのまま 1 行で書く。数字は自分で作らず、道具で読んだものだけを使う。",
        "parameters": { "type": "object", "properties": {
            "title": { "type": "string", "description": "グラフの題名（60 字まで）" },
            "type": { "type": "string", "enum": ["line", "bar", "pie"], "description": "折れ線（時間の流れ）・棒（比べる）・円（割合。系列は 1 つ）" },
            "labels": { "type": "array", "items": { "type": "string" }, "description": "横軸のラベル（日付・名前など。400 個まで）" },
            "series": { "type": "array", "description": "系列（8 個まで）。values は labels と同じ数。ない日は null", "items": { "type": "object", "properties": {
                "name": { "type": "string" },
                "values": { "type": "array", "items": { "type": ["number", "null"] } }
            }, "required": ["name", "values"] } },
            "unit": { "type": "string", "description": "単位（kg・分・円など）" }
        }, "required": ["title", "type", "labels", "series"] }
    } })
}

/// 入力を確かめて、(題名, HTML) を返す
pub fn build(v: &Value) -> Result<(String, String), String> {
    let title: String = v["title"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("題名がありません")?.chars().take(60).collect();
    let kind = v["type"].as_str().unwrap_or("line");
    if !["line", "bar", "pie"].contains(&kind) {
        return Err("type は line・bar・pie のどれかです".into());
    }
    let labels: Vec<String> = v["labels"]
        .as_array()
        .ok_or("labels がありません")?
        .iter()
        .map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string()).chars().take(40).collect())
        .collect();
    if labels.is_empty() || labels.len() > MAX_POINTS {
        return Err(format!("labels は 1〜{MAX_POINTS} 個です"));
    }
    let series = v["series"].as_array().ok_or("series がありません")?;
    if series.is_empty() || series.len() > MAX_SERIES {
        return Err(format!("series は 1〜{MAX_SERIES} 個です"));
    }
    if kind == "pie" && series.len() != 1 {
        return Err("円グラフの系列は 1 つです".into());
    }
    let mut sets = Vec::new();
    for s in series {
        let name: String = s["name"].as_str().unwrap_or("値").chars().take(40).collect();
        let values: Vec<Value> = s["values"]
            .as_array()
            .ok_or("values がありません")?
            .iter()
            .map(|x| x.as_f64().filter(|f| f.is_finite()).map_or(Value::Null, |f| json!(f)))
            .collect();
        if values.len() != labels.len() {
            return Err(format!("「{name}」の values の数（{}）が labels の数（{}）と違います", values.len(), labels.len()));
        }
        sets.push(json!({ "name": name, "values": values }));
    }
    let unit: String = v["unit"].as_str().unwrap_or_default().chars().take(10).collect();
    let data = json!({ "type": kind, "labels": labels, "series": sets, "unit": unit }).to_string().replace("</", "<\\/");
    let html = format!(
        r#"<div style="padding:16px;font-family:'BIZ UDPGothic',sans-serif">
<h2 style="font-size:16px;margin:0 0 12px">{t}</h2>
<div style="position:relative;height:360px"><canvas id="c"></canvas></div>
</div>
<script>
const d = {data};
const dark = matchMedia('(prefers-color-scheme: dark)').matches;
const fg = dark ? '#E6EAF2' : '#1B2233', grid = dark ? 'rgba(230,234,242,.15)' : 'rgba(27,34,51,.12)';
const colors = ['#4CC9E0', '#FAC775', '#7BD88F', '#F28B82', '#B39DDB', '#FFB74D', '#90A4AE', '#F06292'];
Chart.defaults.color = fg;
Chart.defaults.font.family = "'BIZ UDPGothic', sans-serif";
const pie = d.type === 'pie';
new Chart(document.getElementById('c'), {{
  type: d.type,
  data: {{ labels: d.labels, datasets: d.series.map((s, i) => ({{
    label: s.name, data: s.values, spanGaps: true, tension: .25,
    borderColor: pie ? (dark ? '#0B1020' : '#fff') : colors[i % colors.length],
    backgroundColor: pie ? d.labels.map((_, j) => colors[j % colors.length]) : colors[i % colors.length] + (d.type === 'bar' ? 'CC' : '33'),
    pointRadius: d.labels.length > 60 ? 0 : 3
  }})) }},
  options: {{
    maintainAspectRatio: false,
    plugins: {{ legend: {{ display: pie || d.series.length > 1 }},
      tooltip: {{ callbacks: {{ label: (c) => `${{c.dataset.label}}: ${{c.formattedValue}}${{d.unit ? ' ' + d.unit : ''}}` }} }} }},
    scales: pie ? {{}} : {{ x: {{ grid: {{ color: grid }} }}, y: {{ grid: {{ color: grid }}, title: {{ display: !!d.unit, text: d.unit }} }} }}
  }}
}});
</script>"#,
        t = escape(&title)
    );
    Ok((title, html))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 数字からグラフの_html_を作り_chart_js_を読む() {
        let (t, h) = build(&json!({ "title": "体重 <週>", "type": "line", "labels": ["12/1", "12/2"], "series": [{ "name": "体重", "values": [70.1, null] }], "unit": "kg" })).unwrap();
        assert_eq!(t, "体重 <週>");
        assert!(h.contains("体重 &lt;週&gt;"));
        assert!(h.contains("new Chart("));
        assert!(h.contains("[70.1,null]"));
        assert!(crate::artifact::libs_for(crate::artifact::Kind::Html, &h).chart);
    }

    #[test]
    fn 数の合わない系列と中身を閉じる文字を断る_閉じない() {
        assert!(build(&json!({ "title": "x", "type": "bar", "labels": ["a", "b"], "series": [{ "name": "s", "values": [1] }] })).is_err());
        assert!(build(&json!({ "title": "x", "type": "pie", "labels": ["a"], "series": [{ "name": "s", "values": [1] }, { "name": "t", "values": [2] }] })).is_err());
        assert!(build(&json!({ "title": "x", "type": "radar", "labels": ["a"], "series": [{ "name": "s", "values": [1] }] })).is_err());
        let (_, h) = build(&json!({ "title": "x", "type": "bar", "labels": ["</script><b>"], "series": [{ "name": "s", "values": [1] }] })).unwrap();
        assert!(!h.contains("</script><b>"));
    }
}
