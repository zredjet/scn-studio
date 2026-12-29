//! Wave 4 T5-16（作品専用 MCP サーバー `scn mcp` と項目出自記録）のコア結合テスト。

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

use scn_core::mcp::McpServer;
use scn_core::provenance::{
    BODY_KEY, read_provenance, record_field_provenance, record_line_provenance,
};
use serde_json::{Value, json};

fn temp_mcp_project(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "scn-core-mcp-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("story")).unwrap();
    fs::create_dir_all(dir.join("bible/types")).unwrap();
    fs::create_dir_all(dir.join("bible/entries/character")).unwrap();
    fs::write(
        dir.join("project.toml"),
        "format_version = 0\n\n[project]\ntitle = \"MCPテスト\"\nstart = \"s01\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("concept.md"),
        "---\ntitle: MCPテスト\nlogline: テスト企画\n---\n企画の本文。\n",
    )
    .unwrap();
    fs::write(
        dir.join("bible/types/character.yaml"),
        "name: キャラクター\nbuiltin: character\nfields:\n  - { key: name, label: 名前, type: text }\n  - { key: want, label: 欲求, type: text }\n",
    )
    .unwrap();
    fs::write(
        dir.join("bible/entries/character/akari.md"),
        "---\nid: akari\nname: 灯\nwant: 卒業までに放送を成功させる\n---\nメモ本文。\n",
    )
    .unwrap();
    fs::write(
        dir.join("story/ch01.scn"),
        "## 屋上 #s01\n夕暮れの風。\n灯「こんにちは」 ^a001\n@エンディング end_ok\n",
    )
    .unwrap();
    dir
}

fn call(server: &McpServer, msg: Value) -> Value {
    let line = serde_json::to_string(&msg).unwrap();
    let reply = server.handle_line(&line).expect("response expected");
    serde_json::from_str(&reply).unwrap()
}

#[test]
fn mcp_initialize_read_tools_and_resources() {
    let dir = temp_mcp_project("read");
    let server = McpServer::new(dir.clone(), false);

    // initialize
    let init = call(
        &server,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26" }
        }),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["serverInfo"]["name"], "scn-studio");

    // 通知は応答なし。
    assert!(
        server
            .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .is_none()
    );

    // tools/list（読み書き 13 本）。
    let list = call(
        &server,
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    );
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 13);

    // project_summary / check(stage=2) / entry_usage / entry_impact_scope / search_story / overview / relation_graph
    let summary = call(
        &server,
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "project_summary", "arguments": {} } }),
    );
    assert_eq!(summary["result"]["isError"], false);
    assert_eq!(summary["result"]["structuredContent"]["scene_count"], 1);

    let check2 = call(
        &server,
        json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "check", "arguments": { "stage": 2 } } }),
    );
    assert_eq!(check2["result"]["isError"], false);
    assert!(check2["result"]["structuredContent"]["stage2"].is_object());

    let usage = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": { "name": "entry_usage", "arguments": { "path": "bible/entries/character/akari.md" } }
        }),
    );
    assert_eq!(usage["result"]["isError"], false);
    assert_eq!(usage["result"]["structuredContent"]["lines"], 1);

    let impact = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 6, "method": "tools/call",
            "params": { "name": "entry_impact_scope", "arguments": { "path": "bible/entries/character/akari.md" } }
        }),
    );
    assert_eq!(impact["result"]["isError"], false);

    let search = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": { "name": "search_story", "arguments": { "query": "こんにちは", "body_only": true } }
        }),
    );
    assert_eq!(
        search["result"]["structuredContent"]["hits"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // resources/list & resources/read
    let res_list = call(
        &server,
        json!({ "jsonrpc": "2.0", "id": 8, "method": "resources/list" }),
    );
    assert!(res_list["result"]["resources"].as_array().unwrap().len() >= 5);
    let concept = call(
        &server,
        json!({ "jsonrpc": "2.0", "id": 9, "method": "resources/read", "params": { "uri": "scn://project/concept" } }),
    );
    assert!(
        concept["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("テスト企画")
    );

    // パス脱出は拒否。
    let evil = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 10, "method": "tools/call",
            "params": { "name": "read_entry", "arguments": { "path": "../project.toml" } }
        }),
    );
    assert_eq!(evil["result"]["isError"], true);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_write_tools_and_read_only_mode() {
    let dir = temp_mcp_project("write");
    let ro = McpServer::new(dir.clone(), true);

    // read-only は書き込みツールをリストに含めず、直接呼び出しも拒否する。
    let ro_list = call(
        &ro,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    );
    assert_eq!(ro_list["result"]["tools"].as_array().unwrap().len(), 9);
    let blocked = call(
        &ro,
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "create_entry", "arguments": { "type_id": "character", "id": "tsumugi", "name": "紬" } }
        }),
    );
    assert_eq!(blocked["result"]["isError"], true);

    // 通常モードでは安全更新＋出自記録＋行ID付与が通る。
    let rw = McpServer::new(dir.clone(), false);
    let created = call(
        &rw,
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "create_entry", "arguments": { "type_id": "character", "id": "tsumugi", "name": "紬" } }
        }),
    );
    assert_eq!(created["result"]["isError"], false);
    assert!(dir.join("bible/entries/character/tsumugi.md").is_file());

    // set_entry_field + provenance 同時記録。
    let updated = call(
        &rw,
        json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {
                "name": "set_entry_field",
                "arguments": {
                    "path": "bible/entries/character/akari.md",
                    "key": "want",
                    "value": "みんなと笑って卒業する",
                    "provenance_task": "external:claude-code",
                    "provenance_model": "claude-opus"
                }
            }
        }),
    );
    assert_eq!(updated["result"]["isError"], false);
    assert_eq!(
        updated["result"]["structuredContent"]["provenance_recorded"],
        true
    );

    // assign_line_ids で行IDの無い「夕暮れの風。」に行IDが付き、出自も記録される。
    let fmt = call(
        &rw,
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": {
                "name": "assign_line_ids",
                "arguments": {
                    "provenance_task": "external:codex",
                    "provenance_model": "gpt"
                }
            }
        }),
    );
    assert_eq!(fmt["result"]["isError"], false);
    assert_eq!(fmt["result"]["structuredContent"]["assigned_count"], 1);
    assert_eq!(fmt["result"]["structuredContent"]["provenance_recorded"], 1);

    // serve() で stdio ストリーム往復を確認。
    let input = format!(
        "{}\n{}\n",
        json!({"jsonrpc":"2.0","id":10,"method":"ping"}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    );
    let mut output = Vec::new();
    rw.serve(Cursor::new(input.as_bytes()), &mut output)
        .unwrap();
    let lines: Vec<&str> = std::str::from_utf8(&output).unwrap().lines().collect();
    assert_eq!(lines.len(), 1);
    let ping_res: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(ping_res["id"], 10);

    // record_field_provenance 直接テスト（#body と通常キー）。
    record_field_provenance(
        &dir,
        "concept.md",
        &["logline".to_owned(), BODY_KEY.to_owned()],
        "ai",
        "external:agy",
        "gemini",
    )
    .unwrap();
    let prov = read_provenance(&dir).unwrap();
    assert!(
        prov.latest_fields()
            .contains_key(&("concept.md", "logline"))
    );
    assert!(prov.latest_fields().contains_key(&("concept.md", BODY_KEY)));
    assert!(
        prov.latest_fields()
            .contains_key(&("bible/entries/character/akari.md", "want"))
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_jsonrpc_strict_protocol_and_validation() {
    let dir = temp_mcp_project("strict-rpc");
    let server = McpServer::new(dir.clone(), false);

    // JSON-RPC 2.0 バッチ処理（通知は応答に含めない）。
    let batch_req = json!([
        { "jsonrpc": "2.0", "id": 1, "method": "ping" },
        { "jsonrpc": "2.0", "method": "notifications/initialized" },
        { "jsonrpc": "2.0", "id": "two", "method": "ping" }
    ])
    .to_string();
    let batch_reply: Value =
        serde_json::from_str(&server.handle_line(&batch_req).unwrap()).unwrap();
    let arr = batch_reply.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["id"], 1);
    assert_eq!(arr[1]["id"], "two");

    // 通知のみのバッチは応答なし、空バッチは -32600。
    assert!(
        server
            .handle_line(r#"[{"jsonrpc":"2.0","method":"notifications/initialized"}]"#)
            .is_none()
    );
    let empty_batch: Value = serde_json::from_str(&server.handle_line("[]").unwrap()).unwrap();
    assert_eq!(empty_batch["error"]["code"], -32600);

    // 不正 jsonrpc / 不正 id 型（null・boolean）は -32600。
    let bad_ver: Value = serde_json::from_str(
        &server
            .handle_line(r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(bad_ver["error"]["code"], -32600);
    let bad_id: Value = serde_json::from_str(
        &server
            .handle_line(r#"{"jsonrpc":"2.0","id":true,"method":"ping"}"#)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(bad_id["error"]["code"], -32600);

    // id 付き notifications/* は握りつぶさず -32601 を返す。
    let id_notif = call(
        &server,
        json!({ "jsonrpc": "2.0", "id": 9, "method": "notifications/initialized" }),
    );
    assert_eq!(id_notif["error"]["code"], -32601);

    // 引数の厳格型検査：boolean 位置に文字列 "true" を渡すと -32602。
    let bad_bool = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 11, "method": "tools/call",
            "params": { "name": "assign_line_ids", "arguments": { "check_only": "true" } }
        }),
    );
    assert_eq!(bad_bool["error"]["code"], -32602);

    // provenance_task だけの片側指定は -32602。
    let half_prov = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 12, "method": "tools/call",
            "params": {
                "name": "set_entry_field",
                "arguments": {
                    "path": "bible/entries/character/akari.md",
                    "key": "want",
                    "value": "別の欲求",
                    "provenance_task": "external:claude-code"
                }
            }
        }),
    );
    assert_eq!(half_prov["error"]["code"], -32602);

    // MCP record_provenance は origin: "human" を拒否。
    let human_origin = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 13, "method": "tools/call",
            "params": {
                "name": "record_provenance",
                "arguments": {
                    "file": "bible/entries/character/akari.md",
                    "keys": ["want"],
                    "origin": "human",
                    "task": "external:claude-code",
                    "model": "claude-opus"
                }
            }
        }),
    );
    assert_eq!(human_origin["result"]["isError"], true);

    // 相対パス正規化（./ 付きでも entry_usage が見つかる）。
    let usage = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 14, "method": "tools/call",
            "params": { "name": "entry_usage", "arguments": { "path": "./bible/entries/character/akari.md" } }
        }),
    );
    assert_eq!(usage["result"]["isError"], false);
    assert_eq!(usage["result"]["structuredContent"]["lines"], 1);

    // Unix: read-only MCP でも plot/ 外部 symlink からは機密ファイルを漏らさない。
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside =
            std::env::temp_dir().join(format!("scn-core-mcp-secret-{}", std::process::id()));
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&outside).unwrap();
        fs::write(
            outside.join("leak.md"),
            "---\nroute: secret\n---\nTOP_SECRET_DATA\n",
        )
        .unwrap();
        symlink(&outside, dir.join("plot")).unwrap();

        let ro = McpServer::new(dir.clone(), true);
        let res = call(
            &ro,
            json!({
                "jsonrpc": "2.0", "id": 15, "method": "resources/read",
                "params": { "uri": "scn://project/synopses" }
            }),
        );
        let body = res["result"]["contents"][0]["text"].as_str().unwrap_or("");
        assert!(!body.contains("TOP_SECRET_DATA"), "{body}");
        let _ = fs::remove_dir_all(&outside);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_safe_writes_conflicts_and_provenance_locking() {
    let dir = temp_mcp_project("safe-writes");
    let server = McpServer::new(dir.clone(), false);

    // 1. 変更のない no-op 更新では provenance を刻まない。
    let noop = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {
                "name": "set_entry_field",
                "arguments": {
                    "path": "bible/entries/character/akari.md",
                    "key": "want",
                    "value": "卒業までに放送を成功させる",
                    "provenance_task": "external:codex",
                    "provenance_model": "gpt"
                }
            }
        }),
    );
    assert_eq!(noop["result"]["isError"], false);
    assert_eq!(
        noop["result"]["structuredContent"]["provenance_recorded"],
        false
    );
    assert!(!dir.join("ai/provenance.jsonl").exists());

    // 2. まず AI 出自を刻み、その後 MCP から provenance 無しで別変更しても人の ai-edited には化けない。
    let ai_edit = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {
                "name": "set_entry_field",
                "arguments": {
                    "path": "bible/entries/character/akari.md",
                    "key": "want",
                    "value": "放送室を守る",
                    "provenance_task": "external:codex",
                    "provenance_model": "gpt"
                }
            }
        }),
    );
    assert_eq!(ai_edit["result"]["isError"], false);
    let second_edit = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {
                "name": "set_entry_field",
                "arguments": {
                    "path": "bible/entries/character/akari.md",
                    "key": "want",
                    "value": "放送室をみんなで守る"
                }
            }
        }),
    );
    assert_eq!(second_edit["result"]["isError"], false);
    let prov = read_provenance(&dir).unwrap();
    let want_entry = prov
        .latest_fields()
        .get(&("bible/entries/character/akari.md", "want"))
        .copied()
        .unwrap();
    assert_eq!(want_entry.origin, "ai");

    // 3. 古い seen で衝突したときは isError: true + structuredContent.kind == "conflict"。
    let conflict = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {
                "name": "set_entry_field",
                "arguments": {
                    "path": "bible/entries/character/akari.md",
                    "key": "want",
                    "value": "衝突テスト",
                    "seen": "---\nid: akari\nname: 灯\nwant: 卒業までに放送を成功させる\n---\nメモ本文。\n"
                }
            }
        }),
    );
    assert_eq!(conflict["result"]["isError"], true);
    assert_eq!(
        conflict["result"]["structuredContent"]["edit"]["kind"],
        "conflict"
    );

    // 4. フロントマター無しファイルへの #body フロントマター注入と未終端フロントマター更新は拒否する。
    fs::create_dir_all(dir.join("ideas")).unwrap();
    fs::write(dir.join("ideas/plain.md"), "素のアイデアメモ。\n").unwrap();
    let inject = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": {
                "name": "set_entry_field",
                "arguments": {
                    "path": "ideas/plain.md",
                    "key": "#body",
                    "value": "---\nid: hacked\n---\n本文"
                }
            }
        }),
    );
    assert_eq!(inject["result"]["isError"], true);
    assert_eq!(
        inject["result"]["structuredContent"]["edit"]["kind"],
        "unsupported"
    );

    fs::write(
        dir.join("bible/entries/character/broken.md"),
        "---\nid: broken\nname: 壊れ\n",
    )
    .unwrap();
    let unterminated = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 6, "method": "tools/call",
            "params": {
                "name": "set_entry_field",
                "arguments": {
                    "path": "bible/entries/character/broken.md",
                    "key": "#body",
                    "value": "本文追記"
                }
            }
        }),
    );
    assert_eq!(unterminated["result"]["isError"], true);

    // 5. Windows 予約名 CON のエントリ作成は拒否。
    let reserved = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": {
                "name": "create_entry",
                "arguments": { "type_id": "character", "id": "CON", "name": "予約名" }
            }
        }),
    );
    assert_eq!(reserved["result"]["isError"], true);

    // 6. assign_line_ids の check_only、story 外 symlink、同一実体重複 symlink の拒否。
    let check_res = call(
        &server,
        json!({
            "jsonrpc": "2.0", "id": 8, "method": "tools/call",
            "params": { "name": "assign_line_ids", "arguments": { "check_only": true } }
        }),
    );
    assert_eq!(check_res["result"]["isError"], false);
    assert_eq!(
        check_res["result"]["structuredContent"]["assigned_count"],
        1
    );
    assert!(
        !fs::read_to_string(dir.join("story/ch01.scn"))
            .unwrap()
            .contains("夕暮れの風。 ^")
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        // 同一実体ファイルへの symlink エイリアス（story/alias.scn -> ch01.scn）は拒否。
        symlink(dir.join("story/ch01.scn"), dir.join("story/alias.scn")).unwrap();
        let dup_alias = call(
            &server,
            json!({
                "jsonrpc": "2.0", "id": 9, "method": "tools/call",
                "params": { "name": "assign_line_ids", "arguments": {} }
            }),
        );
        assert_eq!(dup_alias["result"]["isError"], true);
        fs::remove_file(dir.join("story/alias.scn")).unwrap();

        // story/ 外を指す symlink（story/escape.scn -> ../concept.md）は拒否。
        fs::write(dir.join("outside.scn"), "## 外 #s99\n外の行。\n").unwrap();
        symlink(dir.join("outside.scn"), dir.join("story/escape.scn")).unwrap();
        let esc = call(
            &server,
            json!({
                "jsonrpc": "2.0", "id": 10, "method": "tools/call",
                "params": { "name": "assign_line_ids", "arguments": {} }
            }),
        );
        assert_eq!(esc["result"]["isError"], true);
        fs::remove_file(dir.join("story/escape.scn")).unwrap();
        fs::remove_file(dir.join("outside.scn")).unwrap();
    }

    // 7. 存在しないキー・不正行ID・存在しない行IDの出自記録は拒否。
    assert!(
        record_field_provenance(
            &dir,
            "bible/entries/character/akari.md",
            &["nonexistent_key".to_owned()],
            "ai",
            "t",
            "m"
        )
        .is_err()
    );
    assert!(record_line_provenance(&dir, &["BAD!".to_owned()], "ai", "t", "m").is_err());
    assert!(record_line_provenance(&dir, &["zzzz".to_owned()], "ai", "t", "m").is_err());

    // 8. 並列スレッドから同時に record_field_provenance を呼んでも全件失われずに残る（ロックファイル検証）。
    fs::remove_file(dir.join("ai/provenance.jsonl")).unwrap();
    let mut handles = Vec::new();
    for i in 0..8 {
        let root = dir.clone();
        handles.push(std::thread::spawn(move || {
            record_field_provenance(
                &root,
                "bible/entries/character/akari.md",
                &["want".to_owned()],
                "ai",
                &format!("external:worker-{i}"),
                "model",
            )
            .unwrap();
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let concurrent = read_provenance(&dir).unwrap();
    assert_eq!(concurrent.records.len(), 8);
    assert!(concurrent.problems.is_empty());

    let _ = fs::remove_dir_all(&dir);
}
