//! One explicit, read-only GitHub lookup. Keep the rollup tied to the
//! reported remote commit even when it differs from the local checkout.
use super::{run, version, Path, Version, R};
use serde_json::{json, Value};

const QUERY: &str = r#"query AstrismReview($owner:String!, $name:String!, $head:String!, $base:String!) {
  repository(owner:$owner, name:$name) {
    nameWithOwner
    pullRequests(headRefName:$head, baseRefName:$base, first:20, orderBy:{field:UPDATED_AT,direction:DESC}) {
      pageInfo { hasNextPage }
      nodes {
        number state isDraft reviewDecision mergeStateStatus
        headRepository { nameWithOwner }
        baseRefName headRefName headRefOid
        commits(last:1) { nodes { commit {
          oid
          statusCheckRollup {
            state
            contexts(first:100) {
              totalCount
              nodes {
                ... on CheckRun { name status conclusion }
                ... on StatusContext { context state }
              }
            }
          }
        } } }
      }
    }
  }
}"#;

pub fn pr_status(c: &Path, b: &Path, expected: &Version) -> R<Value> {
    let v = version(c, b)?;
    if &v != expected {
        return Err("审阅来源或远端已变化，请刷新再查询".into());
    }
    let slug = v
        .remote
        .as_deref()
        .ok_or("需要唯一且方向一致的 GitHub 远端")?;
    let (owner, name) = slug.split_once('/').ok_or("无效 GitHub 仓库")?;
    if v.branch == v.base {
        return Err("请在功能分支上查询 PR".into());
    }
    let raw = run(
        c,
        "gh",
        &[
            "api",
            "graphql",
            "--hostname",
            "github.com",
            "-f",
            &format!("query={QUERY}"),
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
            "-f",
            &format!("head={}", v.branch),
            "-f",
            &format!("base={}", v.base),
        ],
        false,
    )
    .map_err(|e| format!("查询 PR / CI 失败，请检查 gh 登录和仓库权限：{e}"))?;
    if version(c, b)? != v {
        return Err("查询期间工作树或远端已变化，已丢弃结果".into());
    }
    let data: Value = serde_json::from_str(&raw).map_err(|_| "GitHub 响应不是有效 JSON")?;
    parse(&data, slug, &v)
}

fn parse(data: &Value, slug: &str, v: &Version) -> R<Value> {
    let repo = &data["data"]["repository"];
    let same_repo = |r: &Value| {
        r["nameWithOwner"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(slug))
    };
    if data
        .get("errors")
        .is_some_and(|e| !e.as_array().is_some_and(Vec::is_empty))
        || !same_repo(repo)
    {
        return Err("GitHub 返回错误或仓库与已确认的远端不一致".into());
    }
    let pulls = &repo["pullRequests"];
    let more = pulls["pageInfo"]["hasNextPage"]
        .as_bool()
        .ok_or("缺少 PR 分页信息")?;
    let mut candidates = pulls["nodes"]
        .as_array()
        .ok_or("缺少 PR 列表")?
        .iter()
        .filter(|pr| {
            same_repo(&pr["headRepository"])
                && pr["headRefName"] == v.branch
                && pr["baseRefName"] == v.base
        });
    // An open PR is relevant even before the local commit has been pushed.
    // Closed and merged history must match the actual local commit.
    let mut open = candidates.clone().filter(|pr| pr["state"] == "OPEN");
    let first = open.next();
    if open.next().is_some() {
        return Err("多个候选 PR，请在 GitHub 核对来源".into());
    }
    let Some(pr) = first.or_else(|| {
        candidates.find(|pr| {
            pr["headRefOid"] == v.head && matches!(pr["state"].as_str(), Some("MERGED" | "CLOSED"))
        })
    }) else {
        return Ok(json!({"pr":null, "more":more}));
    };
    let number = pr["number"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("无效 PR 编号")?;
    let head = pr["headRefOid"]
        .as_str()
        .filter(|s| matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("无效 PR 提交")?;
    let commit = &pr["commits"]["nodes"][0]["commit"];
    if commit["oid"] != head {
        return Err("PR 提交与检查来源不一致，请重新查询".into());
    }
    let rollup = &commit["statusCheckRollup"];
    let mut checks = Vec::new();
    let mut total = 0;
    if !rollup.is_null() {
        let contexts = &rollup["contexts"];
        total = contexts["totalCount"].as_u64().ok_or("缺少 CI 检查数量")?;
        for check in contexts["nodes"].as_array().ok_or("缺少 CI 检查详情")? {
            let name = check["name"]
                .as_str()
                .or_else(|| check["context"].as_str())
                .ok_or("无效 CI 检查")?;
            let state = check["conclusion"]
                .as_str()
                .or_else(|| check["state"].as_str())
                .or_else(|| check["status"].as_str())
                .unwrap_or("UNKNOWN");
            checks.push(json!({"name":name,"state":state}));
        }
        if total < checks.len() as u64 {
            return Err("CI 检查数量不一致".into());
        }
    }
    Ok(json!({"more":more, "pr":{
        "number":number,"url":format!("https://github.com/{slug}/pull/{number}"),
        "state":pr["state"],"draft":pr["isDraft"],"review":pr["reviewDecision"],
        "merge":pr["mergeStateStatus"],"head":head,"current":head==v.head,
        "ci":rollup["state"],"total":total,"checks":checks
    }}))
}
