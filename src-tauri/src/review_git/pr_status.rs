//! Read-only GitHub lookups. Keep the rollup tied to the
//! reported remote commit even when it differs from the local checkout.
use super::{capture, run, version, Path, Version, R};
use serde_json::{json, Value};

const QUERY: &str = r#"query AstrismReview($owner:String!, $name:String!, $head:String!, $base:String) {
  repository(owner:$owner, name:$name) {
    nameWithOwner
    pullRequests(headRefName:$head, baseRefName:$base, first:20, orderBy:{field:UPDATED_AT,direction:DESC}) {
      pageInfo { hasNextPage }
      nodes {
        number title state isDraft reviewDecision mergeStateStatus mergeable author { login }
        headRepository { nameWithOwner }
        baseRefName headRefName headRefOid
        commits(last:1) { nodes { commit {
          oid
          statusCheckRollup {
            state
            contexts(first:100) {
              totalCount
              nodes {
                ... on CheckRun { name status conclusion detailsUrl }
                ... on StatusContext { context state targetUrl }
              }
            }
          }
        } } }
      }
    }
  }
}"#;

fn pr_status(c: &Path, slug: &str, v: &Version) -> R<Value> {
    let (owner, name) = slug.split_once('/').ok_or("无效 GitHub 仓库")?;
    let query = format!("query={QUERY}");
    let owner = format!("owner={owner}");
    let name = format!("name={name}");
    let head = format!("head={}", v.branch);
    let base = format!("base={}", v.base);
    let mut args = vec![
        "api",
        "graphql",
        "--hostname",
        "github.com",
        "-f",
        &query,
        "-f",
        &owner,
        "-f",
        &name,
        "-f",
        &head,
    ];
    // A manually added origin can lack refs/remotes/<remote>/HEAD.
    // Read the actual PR base in that case. Never infer a push or merge target.
    if v.branch != v.base {
        args.extend(["-f", &base]);
    }
    let raw = run(c, "gh", &args, false)
        .map_err(|e| format!("查询 PR / CI 失败，请检查 gh 登录和仓库权限：{e}"))?;
    let data: Value = serde_json::from_str(&raw).map_err(|_| "GitHub 响应不是有效 JSON")?;
    parse(&data, slug, v)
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
                && pr["baseRefName"].as_str().is_some_and(|base| {
                    !base.is_empty() && base != v.branch && (v.branch == v.base || base == v.base)
                })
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
            let url = check["detailsUrl"]
                .as_str()
                .or_else(|| check["targetUrl"].as_str())
                .filter(|s| s.starts_with("https://"));
            checks.push(json!({"name":name,"state":state,"url":url}));
        }
        if total < checks.len() as u64 {
            return Err("CI 检查数量不一致".into());
        }
    }
    Ok(json!({"more":more, "pr":{
        "number":number,"base":pr["baseRefName"],"url":format!("https://github.com/{slug}/pull/{number}"),
        "title":pr["title"],"author":pr["author"]["login"],"mergeable":pr["mergeable"],
        "state":pr["state"],"draft":pr["isDraft"],"review":pr["reviewDecision"],
        "merge":pr["mergeStateStatus"],"head":head,"current":head==v.head,
        "ci":rollup["state"],"total":total,"checks":checks
    }}))
}

#[derive(serde::Deserialize)]
pub struct GithubSelection {
    number: u64,
    head: String,
    attempt: Option<u64>,
    base: Option<String>,
}

const REVIEWS: &str = r#"query AstrismComments($owner:String!, $name:String!, $number:Int!) {
  repository(owner:$owner,name:$name) {
    nameWithOwner
    pullRequest(number:$number) {
      number headRepository { nameWithOwner } headRefName baseRefName headRefOid
      reviews(last:20) {
        totalCount nodes { author { login } state bodyText submittedAt commit { oid } }
      }
      comments(last:20) {
        totalCount nodes { author { login } bodyText createdAt }
      }
      reviewThreads(last:20) {
        totalCount nodes {
          path line originalLine diffSide isOutdated isResolved
          comments(last:5) { totalCount nodes { author { login } bodyText createdAt commit { oid } } }
        }
      }
    }
  }
}"#;

fn reviews(c: &Path, slug: &str, v: &Version, selected: &GithubSelection) -> R<Value> {
    let (owner, name) = slug.split_once('/').ok_or("无效 GitHub 仓库")?;
    let raw = run(
        c,
        "gh",
        &[
            "api",
            "graphql",
            "--hostname",
            "github.com",
            "-f",
            &format!("query={REVIEWS}"),
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
            "-F",
            &format!("number={}", selected.number),
        ],
        false,
    )?;
    let data: Value = serde_json::from_str(&raw).map_err(|_| "无法解析 GitHub 评论")?;
    let repo = &data["data"]["repository"];
    let pr = &repo["pullRequest"];
    if data
        .get("errors")
        .is_some_and(|e| !e.as_array().is_some_and(Vec::is_empty))
        || ![repo, &pr["headRepository"]].into_iter().all(|r| {
            r["nameWithOwner"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(slug))
        })
        || pr["number"] != selected.number
        || pr["headRefName"] != v.branch
        || selected.base.as_deref().is_none_or(|base| {
            pr["baseRefName"] != base
                || base.is_empty()
                || base == v.branch
                || (v.branch != v.base && base != v.base)
        })
        || pr["headRefOid"] != selected.head
    {
        return Err("PR 来源或提交发生变化，请重新查询。".into());
    }
    Ok(pr.clone())
}

fn verify_run(row: &Value, slug: &str, head: &str) -> R<()> {
    if row["head_sha"] != head
        || !row["repo"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(slug))
        || !row["id"].as_u64().is_some_and(|id| id > 0)
        || !row["run_attempt"].as_u64().is_some_and(|n| n > 0)
    {
        return Err("GitHub Actions 返回的仓库、提交或运行标识不匹配。".into());
    }
    Ok(())
}

fn actions(c: &Path, slug: &str, head: &str) -> R<Value> {
    if !matches!(head.len(), 40 | 64) || !head.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("当前分支还没有可查询的提交。".into());
    }
    let path = format!("repos/{slug}/actions/runs?head_sha={head}&per_page=25");
    let fields = "{total: .total_count, items: [.workflow_runs[] | {id,name,run_attempt,event,status,conclusion,head_sha,repo:.repository.full_name}]}";
    let raw = run(
        c,
        "gh",
        &["api", "--hostname", "github.com", &path, "--jq", fields],
        false,
    )?;
    let data: Value = serde_json::from_str(&raw).map_err(|_| "无法解析 GitHub Actions 列表")?;
    let runs = data["items"].as_array().ok_or("缺少 GitHub Actions 列表")?;
    for row in runs {
        verify_run(row, slug, head)?;
    }
    if !data["total"]
        .as_u64()
        .is_some_and(|n| n >= runs.len() as u64)
    {
        return Err("GitHub Actions 运行数不一致。".into());
    }
    Ok(data)
}

fn failed_log(c: &Path, slug: &str, v: &Version, selected: &GithubSelection) -> R<Value> {
    let attempt = selected
        .attempt
        .filter(|n| *n > 0)
        .ok_or("缺少 Actions 运行尝试编号")?;
    if selected.head != v.head && pr_status(c, slug, v)?["pr"]["head"] != selected.head {
        return Err("PR 已更新，请重新查询 CI。".into());
    }
    let id = selected.number;
    let raw = run(
        c,
        "gh",
        &[
            "api",
            "--hostname",
            "github.com",
            &format!("repos/{slug}/actions/runs/{id}/attempts/{attempt}"),
            "--jq",
            "{id,run_attempt,head_sha,repo:.repository.full_name}",
        ],
        false,
    )?;
    let run: Value = serde_json::from_str(&raw).map_err(|_| "无法核对 Actions 运行来源")?;
    verify_run(&run, slug, &selected.head)?;
    if run["id"] != id || run["run_attempt"] != attempt {
        return Err("Actions 运行或尝试编号变化，请刷新。".into());
    }
    let (text, truncated) = capture(
        c,
        "gh",
        &[
            "run",
            "view",
            &id.to_string(),
            "--repo",
            &format!("github.com/{slug}"),
            "--attempt",
            &attempt.to_string(),
            "--log-failed",
        ],
        false,
        Some(128 * 1024),
    )?;
    Ok(json!({"text":text,"truncated":truncated}))
}

pub fn github_read(
    c: &Path,
    b: &Path,
    expected: &Version,
    action: &str,
    selection: Option<GithubSelection>,
) -> R<Value> {
    let v = version(c, b)?;
    if &v != expected {
        return Err("审阅来源或远端已变化，请刷新再查询".into());
    }
    let slug = v
        .remote
        .as_deref()
        .ok_or("需要唯一且方向一致的 GitHub 远端")?;
    let result = if action == "pr_status" {
        let mut data =
            pr_status(c, slug, &v).unwrap_or_else(|error| json!({"pr":null,"pr_error":error}));
        let head = data["pr"]["head"].as_str().unwrap_or(&v.head).to_owned();
        data["actionHead"] = json!(head);
        match actions(c, slug, &head) {
            Ok(runs) => data["actions"] = runs,
            Err(error) => data["actions_error"] = json!(error),
        }
        data
    } else {
        let selected = selection
            .filter(|s| s.number > 0)
            .ok_or("请先选择 PR 或 Actions 运行")?;
        match action {
            "pr_comments" => reviews(c, slug, &v, &selected)?,
            "actions_log" => failed_log(c, slug, &v, &selected)?,
            _ => return Err("不支持的 GitHub 查询".into()),
        }
    };
    if version(c, b)? != v {
        return Err("查询期间工作树或远端已变化，已丢弃结果".into());
    }
    Ok(result)
}
