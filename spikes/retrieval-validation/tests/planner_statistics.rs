//! SQLite's planner without ANALYZE statistics picks a poor plan for the recursive-CTE graph
//! walk; with statistics it uses the forward primary-key index. Pinned so the production
//! engine remembers to maintain statistics (`ANALYZE` / `PRAGMA optimize`).

use kaiwen_retrieval_spike::{Db, Edge, Mem, VARIANTS};

#[test]
fn recursive_cte_needs_planner_statistics_for_the_forward_index() {
    let db = Db::open_memory(VARIANTS[0]).unwrap();
    db.conn.execute_batch("BEGIN").unwrap();
    for i in 0..3000u64 {
        let id = format!("s{i:05}");
        let m = Mem {
            ws: "wsaa".into(),
            id: id.clone(),
            kind: "n".into(),
            status: "current".into(),
            rev: 1,
            title: "t".into(),
            body: "b".into(),
        };
        db.upsert(&m).unwrap();
        if i > 2 {
            let e = Edge {
                ws: "wsaa".into(),
                src: id,
                dst: format!("s{:05}", i / 2),
                kind: "depends_on".into(),
                weight: 1.0,
                bound_rev: 1,
            };
            db.add_edge(&e).unwrap();
        }
    }
    db.conn.execute_batch("COMMIT").unwrap();
    let q = "WITH RECURSIVE walk(id, depth) AS (SELECT 's00100', 0 UNION SELECT e.dst, w.depth + 1 FROM walk w \
             JOIN edges e ON e.workspace = 'wsaa' AND e.src = w.id AND e.kind = 'depends_on' WHERE w.depth < 2) \
             SELECT id, MIN(depth) FROM walk GROUP BY id";
    let before = db.explain(q, []).unwrap();
    assert!(
        before.contains("idx_edges_in (workspace=?)") && !before.contains("src=?"),
        "measured hazard changed: {before}"
    );
    db.conn.execute_batch("ANALYZE").unwrap();
    let after = db.explain(q, []).unwrap();
    assert!(
        after.contains("PRIMARY KEY (workspace=? AND src=?)"),
        "{after}"
    );
    // the incoming-edge lookup uses its covering index either way
    let inn = db
        .explain(
            "SELECT src, kind, weight FROM edges WHERE workspace = 'wsaa' AND dst = 's00010'",
            [],
        )
        .unwrap();
    assert!(
        inn.contains("COVERING INDEX idx_edges_in (workspace=? AND dst=?)"),
        "{inn}"
    );
}
