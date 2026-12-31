#![allow(dead_code, unused_imports)]
use super::*;
use std::collections::BTreeMap;

    #[test]
    fn substitutes_variables() {
        let mut m = BTreeMap::new();
        m.insert("baseUrl".into(), "https://x.test".into());
        assert_eq!(substitute("{{baseUrl}}/users", &m), "https://x.test/users");
    }

    #[test]
    fn slugs_names() {
        assert_eq!(slugify("Get User 42!"), "get-user-42");
        assert_eq!(slugify(""), "untitled");
    }

    #[test]
    fn evaluates_tests() {
        let resp = ResponseData {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: r#"{"user":{"id":7}}"#.into(),
            bytes: Vec::new(),
            ms: 1,
        };
        let tests = vec![
            Test { kind: "status".into(), target: "".into(), value: "200".into() },
            Test { kind: "json_path".into(), target: "user.id".into(), value: "7".into() },
            Test { kind: "body_contains".into(), target: "".into(), value: "nope".into() },
        ];
        let r = eval_tests(&tests, &resp);
        assert!(r[0].pass && r[1].pass && !r[2].pass);
    }

    #[test]
    fn appends_and_encodes_params() {
        assert_eq!(
            append_params("https://x.test/a?z=1#frag", &[("q".into(), "a b".into())]),
            "https://x.test/a?z=1&q=a%20b#frag"
        );
        assert_eq!(
            append_params("https://x.test/a", &[("q".into(), "1".into())]),
            "https://x.test/a?q=1"
        );
    }

    #[test]
    fn encodes_basic_auth() {
        assert_eq!(b64_encode(b"user:pass"), "dXNlcjpwYXNz");
    }

    #[test]
    fn builds_curl() {
        let w = Wire {
            method: "POST".into(),
            url: "https://x.test/a".into(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body_kind: "raw".into(),
            body: "{\"a\":1}".into(),
            form: Vec::new(),
            files: Vec::new(),
            proxy: String::new(),
            identity: None,
        };
        let c = to_curl(&w);
        assert!(c.contains("-X POST"));
        assert!(c.contains("--data-raw"));
        assert!(c.contains("'{\"a\":1}'"));
    }

    #[test]
    fn dynamic_vars_have_right_shape() {
        let ts: i64 = apply_dynamic("{{$timestamp}}").parse().unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        assert!((now - ts).abs() < 60);
        let g = apply_dynamic("{{$guid}}");
        assert_eq!(g.len(), 36);
        assert_eq!(&g[14..15], "4");
    }

    #[test]
    fn line_diff_marks_changes() {
        let d = line_diff("a\nb\nc", "a\nx\nc");
        assert!(d.contains(&(' ', "a".to_string())));
        assert!(d.contains(&('-', "b".to_string())));
        assert!(d.contains(&('+', "x".to_string())));
    }

    #[test]
    fn schema_fields_parse() {
        let body = r#"{"data":{"__schema":{"types":[
            {"name":"Query","fields":[{"name":"hero"}]},
            {"name":"__Type","fields":[{"name":"name"}]}
        ]}}}"#;
        assert_eq!(schema_field_names(body), vec!["Query.hero".to_string()]);
    }

    #[test]
    fn curl_import_parses() {
        let r = parse_curl(
            "curl -X POST https://api.test/items -H 'Content-Type: application/json' -H 'X-Key: abc' --data-raw '{\"a\":1}'",
        )
        .unwrap();
        assert_eq!(r.method, "POST");
        assert_eq!(r.url, "https://api.test/items");
        assert_eq!(r.headers.len(), 2);
        assert!(r.body.contains("\"a\":1"));
        assert_eq!(r.name, "items");
    }

    #[test]
    fn bru_import_parses() {
        let text = "meta {\n  name: Get thing\n}\nget {\n  url: {{baseUrl}}/things/1\n  body: none\n  auth: bearer\n}\nheaders {\n  Accept: application/json\n}\nauth {\n  bearer {\n    token: {{token}}\n  }\n}\ntests {\n  test(\"status is 200\", function() { expect(res.getStatus()).to.equal(200); });\n}\n";
        let r = parse_bru(text, "fallback");
        assert_eq!(r.name, "Get thing");
        assert_eq!(r.method, "GET");
        assert_eq!(r.url, "{{baseUrl}}/things/1");
        assert_eq!(r.auth_kind, "bearer");
        assert_eq!(r.auth_token, "{{token}}");
        assert_eq!(r.headers.len(), 1);
        assert_eq!(r.tests.len(), 1);
        assert_eq!(r.tests[0].value, "200");
    }

    #[test]
    fn postman_import_parses() {
        let text = r#"{"info":{"name":"T"},"item":[{"name":"Create","request":{
            "method":"POST",
            "url":{"raw":"https://x.test/a?b=1","protocol":"https","host":["x.test"],"path":["a"],"query":[{"key":"b","value":"1"}]},
            "header":[{"key":"Accept","value":"application/json"}],
            "body":{"mode":"raw","raw":"{\"a\":1}"}
        },"event":[{"listen":"test","script":{"exec":["pm.test('s', function(){ pm.response.to.have.status(201); });"]}}]}]}"#;
        let list = import_postman_collection(text).unwrap();
        assert_eq!(list.len(), 1);
        let r = &list[0].1;
        assert_eq!(r.method, "POST");
        assert_eq!(r.url, "https://x.test/a");
        assert_eq!(r.params.len(), 1);
        assert_eq!(r.tests.len(), 1);
        assert_eq!(r.tests[0].kind, "status");
        assert_eq!(r.tests[0].value, "201");
    }

    #[test]
    fn openapi_import_parses() {
        let text = r#"{"openapi":"3.0.0","info":{"title":"T","version":"1"},
            "servers":[{"url":"https://api.test"}],
            "paths":{"/users":{"get":{"operationId":"listUsers",
                "parameters":[{"name":"limit","in":"query","schema":{"type":"integer"},"example":10}]}}}}"#;
        let (list, env) = openapi_to_reqs(text).unwrap();
        assert_eq!(list.len(), 1);
        let r = &list[0].1;
        assert_eq!(r.name, "listUsers");
        assert_eq!(r.url, "{{baseUrl}}/users");
        assert_eq!(r.params.len(), 1);
        assert_eq!(r.params[0].value, "10");
        assert_eq!(env.unwrap().get("baseUrl").unwrap(), "https://api.test");
    }
