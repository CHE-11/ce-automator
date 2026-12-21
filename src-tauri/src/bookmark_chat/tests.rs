use super::*;
use crate::ai::ToolCall;
use crate::bookmarks::{BookmarkNode, BookmarkTree};
use serde_json::Value;

fn sample() -> BookmarkTree {
    let mut tree = BookmarkTree::default();
    tree.bar.children = Some(
        (0..300)
            .map(|i| BookmarkNode {
                id: i.to_string(),
                title: format!("Unrelated article {i}"),
                url: Some(format!("https://example.org/post/{i}")),
                ..Default::default()
            })
            .collect(),
    );
    let link = BookmarkNode {
        id: "late".into(),
        title: "Fabrication".into(),
        url: Some("https://pcb.example/cad".into()),
        ..Default::default()
    };
    tree.other.children = Some(vec![
        BookmarkNode {
            separator: true,
            ..Default::default()
        },
        BookmarkNode {
            id: "f".into(),
            title: "Prototypes".into(),
            children: Some(vec![link]),
            ..Default::default()
        },
    ]);
    tree
}

#[test]
fn searches_beyond_old_cutoff_and_deduplicates_tool_results() {
    let tree = sample();
    let mut index = Index::new(&tree);
    assert_eq!(
        index.stats(),
        json!({"bookmarks":301,"folders":1,"domains":2})
    );
    for query in ["fabricaton", "PCB.example", "PROTOTYPES", "cad"] {
        let result = index.run("search_bookmarks", &json!({"query":query}));
        assert_eq!(result["total"], 1);
        assert_eq!(result["items"][0]["title"], "Fabrication");
    }
    assert_eq!(index.result_count(), 1);
    assert_eq!(
        index.run("list_folders", &Value::Null)["items"][2]["id"],
        "f"
    );
    assert_eq!(index.run("get_folder", &json!({"id":"f"}))["total"], 1);
    assert_eq!(
        index.run("search_bookmarks", &json!({"query":"nothing"}))["total"],
        0
    );
    assert_eq!(index.result_count(), 1);
}

#[test]
fn paging_ranking_and_duplicates() {
    let mut tree = sample();
    tree.other.children.as_mut().unwrap().push(BookmarkNode {
        id: "copy".into(),
        title: "Unrelated article".into(),
        url: Some("https://pcb.example/cad".into()),
        ..Default::default()
    });
    let mut index = Index::new(&tree);
    let page = index.run("search_bookmarks", &json!({"query":"article pcb"}));
    assert_eq!(page["items"][0]["url"], "https://pcb.example/cad");
    assert_eq!(page["nextOffset"], 20);
    let next = index.run(
        "search_bookmarks",
        &json!({"query":"article pcb","offset":20}),
    );
    assert_eq!(next["nextOffset"], 40);
    assert_eq!(index.result_count(), 40);
    let duplicates = index.run("find_duplicates", &Value::Null);
    assert_eq!(duplicates["total"], 2);
    assert_eq!(index.result_count(), 41);
}

#[test]
fn model_gets_only_requested_data_with_matching_call_ids() {
    let tree = sample();
    let mut index = Index::new(&tree);
    let answer = run(&mut index, "Find PCB", |messages| {
        let encoded = serde_json::to_string(messages).unwrap();
        assert!(!encoded.contains("Unrelated article"));
        if messages.len() == 1 {
            assert!(!encoded.contains("Fabrication"));
            return Ok(ToolReply {
                calls: vec![ToolCall {
                    id: "step1".into(),
                    name: "search_bookmarks".into(),
                    arguments: json!({"query":"pcb"}),
                }],
                ..Default::default()
            });
        }
        assert!(matches!(messages.last(), Some(ChatMessage::ToolResult {call_id, ..}) if call_id == "step1"));
        assert!(encoded.contains("Fabrication"));
        Ok(ToolReply { text: "Found it".into(), ..Default::default() })
    }).unwrap();
    assert_eq!(answer.as_deref(), Some("Found it"));
}

#[test]
fn unsupported_tools_fall_back_but_transport_errors_propagate() {
    let tree = sample();
    let mut index = Index::new(&tree);
    assert!(
        run(&mut index, "question", |_| Err(
            "Model does not support tools".into()
        ))
        .unwrap()
        .is_none()
    );
    assert_eq!(
        index.fallback("Where are my PCB bookmarks?")["matches"]["total"],
        1
    );
    assert!(run(&mut index, "question", |_| Err("Rate limited".into())).is_err());
    assert!(
        index
            .run("delete_bookmark", &Value::Null)
            .get("error")
            .is_some()
    );
}
