include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    fn m(v: Value) -> serde_json::Map<String, Value> {
        v.as_object().unwrap().clone()
    }
    fn rend(label: &str, fm: Value) {
        println!("{label}: {:?}", render_page_text(m(fm), None, "B"));
    }
    rend("id string", json!({"id":"abc","title":"T"}));
    rend("id digits", json!({"id":"12345"}));
    rend("id and order", json!({"a":1,"id":"x1","order":"i","b":2}));
    rend("favorite", json!({"favorite":"j","a":1}));
    rend("hideTasks", json!({"hideTasks":true}));
    rend("id number (not string)", json!({"id":5}));
    rend("id null", json!({"id":null,"a":1}));
    rend("id needing escapes", json!({"id":"a\"b\\c\n"}));
    rend("order after others", json!({"a":"x","order":"zz","b":"y"}));
    rend("Id cap", json!({"Id":"x"}));
    rend("only id", json!({"id":"x"}));
    rend(
        "id between nested",
        json!({"a":{"b":[1,{"c":2}]},"id":"x","z":[]}),
    );
    rend("id first and last", json!({"id":"x","a":1,"order":"o"}));
    rend("tags", json!({"tags":["a","b c","#d"]}));
    rend("empty list/map", json!({"a":[],"b":{}}));
    rend("null value", json!({"a":null}));
    rend(
        "string needing quotes",
        json!({"a":"x: y","b":"- z","c":"true","d":"123","e":"","f":"line1\nline2"}),
    );
    rend("title with newline", json!({"title":"a\nb"}));
    rend("long string", json!({"a":"word ".repeat(40)}));
    rend("unicode", json!({"title":"한글 🙂 é"}));
    rend(
        "big nested database-ish",
        json!({"kind":"database","database":{"properties":[{"id":"s","name":"S","type":"select","options":[{"id":"a","name":"A","color":"red"}]}],"views":[{"id":"v","name":"V","type":"table","filters":[{"id":"f","prop":"s","op":"is","value":"a"}]}]}}),
    );
    rend("empty key", json!({"":"v"}));
    rend("key needing quotes", json!({"a: b":"v","- c":"w"}));
    rend("keys with number", json!({"1":"v"}));
    rend("floats", json!({"a":1.5,"b":-0.0,"c":1e21,"d":3.0,"e":0.1}));
    rend("bool", json!({"a":true,"b":false}));
    rend("fm only keys with empty-string values", json!({"a":""}));
    // body handling
    println!("## body variants");
    for b in ["", "x", "x\n", "\n", "\r\n", "---\nnot fm\n"] {
        println!("{b:?}: {:?}", render_page_text(m(json!({"a":1})), None, b));
    }
    for b in ["", "x", "---\nnot fm\n"] {
        println!(
            "empty fm {b:?}: {:?}",
            render_page_text(m(json!({})), None, b)
        );
    }
}
