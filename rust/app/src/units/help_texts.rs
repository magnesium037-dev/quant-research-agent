//! Static `--help`/`-h` screens generated from the ORIGINAL argparse parser by
//! `rust/app/tests/make_help_texts.py` (34 screens: root, 11 subcommands, nested
//! paper/episode/memory/runs actions). Do not edit by hand; regenerate with the script.
//!
//! Text is the original `format_help()` at the default 80-column width with the final
//! newline removed (`write_stdout` adds the platform newline). `Cargo.toml`/`--help` text is
//! compared byte-for-byte by the app cases `help-root`, `help-paper-create`, `help-doctor`.

pub fn help_for(path: &[&str]) -> Option<&'static str> {
    match path {
        [] => Some(
            r#"usage: qagent [-h]
              {ask,chat,allocation,plan,review,backtest,paper,episode,memory,runs,doctor}
              ...

positional arguments:
  {ask,chat,allocation,plan,review,backtest,paper,episode,memory,runs,doctor}
    allocation          查看固定 ETF 策略目标和调仓日期
    plan                按明确持仓生成调仓清单，无需模型
    review              核对原方案后各标的价格变化
    paper               固定 ETF 历史虚拟盘与逐步决策记录
    episode             调查、交易、持仓管理和复盘的完整机会生命周期

options:
  -h, --help            show this help message and exit"#,
        ),
        ["allocation"] => Some(
            r#"usage: qagent allocation [-h]

options:
  -h, --help  show this help message and exit"#,
        ),
        ["ask"] => Some(
            r#"usage: qagent ask [-h] [--file FILE] [--no-thinking] [--portfolio PORTFOLIO]
                  question

positional arguments:
  question

options:
  -h, --help            show this help message and exit
  --file FILE
  --no-thinking         隐藏接口返回的推理内容
  --portfolio PORTFOLIO
                        本次本地会话持仓 JSON，含 cash 和 positions"#,
        ),
        ["backtest"] => Some(
            r#"usage: qagent backtest [-h] --symbols SYMBOLS [SYMBOLS ...] --start START
                       --end END [--lookback {20,60,120}] [--top-k {1,2}]
                       [--rebalance {daily,weekly}]
                       [--initial-cash INITIAL_CASH]

options:
  -h, --help            show this help message and exit
  --symbols SYMBOLS [SYMBOLS ...]
  --start START
  --end END
  --lookback {20,60,120}
  --top-k {1,2}
  --rebalance {daily,weekly}
  --initial-cash INITIAL_CASH"#,
        ),
        ["chat"] => Some(
            r#"usage: qagent chat [-h] [--file FILE] [--plain] [--no-thinking]
                   [--portfolio PORTFOLIO]

options:
  -h, --help            show this help message and exit
  --file FILE
  --plain               使用简易行模式（管道输入自动启用）
  --no-thinking         隐藏接口返回的推理内容
  --portfolio PORTFOLIO
                        本次本地会话持仓 JSON，含 cash 和 positions"#,
        ),
        ["doctor"] => Some(
            r#"usage: qagent doctor [-h] [--online]

options:
  -h, --help  show this help message and exit
  --online"#,
        ),
        ["episode"] => Some(
            r#"usage: qagent episode [-h] {create,status,export,assess,run} ...

positional arguments:
  {create,status,export,assess,run}
    create              冻结明确标的、历史行情与可得材料
    run                 现有单Agent逐时研究、自主交易，并在结束后复盘

options:
  -h, --help            show this help message and exit"#,
        ),
        ["episode", "create"] => Some(
            r#"usage: qagent episode create [-h] --start START --end END
                             [--symbols SYMBOLS [SYMBOLS ...]]
                             [--initial-cash INITIAL_CASH]
                             [--source {akshare,tencent}] --event EVENT
                             --hypothesis HYPOTHESIS
                             [--source-packet SOURCE_PACKET]

options:
  -h, --help            show this help message and exit
  --start START
  --end END
  --symbols SYMBOLS [SYMBOLS ...]
  --initial-cash INITIAL_CASH
  --source {akshare,tencent}
  --event EVENT         当时已经发现的候选机会线索
  --hypothesis HYPOTHESIS
                        需要调查、支持或证伪的初始假设
  --source-packet SOURCE_PACKET
                        用户指定的来源JSON；默认使用2024秋季官方资料包"#,
        ),
        ["episode", "status"] => Some(
            r#"usage: qagent episode status [-h] id

positional arguments:
  id

options:
  -h, --help  show this help message and exit"#,
        ),
        ["episode", "export"] => Some(
            r#"usage: qagent episode export [-h] id

positional arguments:
  id

options:
  -h, --help  show this help message and exit"#,
        ),
        ["episode", "assess"] => Some(
            r#"usage: qagent episode assess [-h] id

positional arguments:
  id

options:
  -h, --help  show this help message and exit"#,
        ),
        ["episode", "run"] => Some(
            r#"usage: qagent episode run [-h] [--steps STEPS] [--stream]
                          [--continue-after-partial]
                          id

positional arguments:
  id

options:
  -h, --help            show this help message and exit
  --steps STEPS
  --stream              使用现有流式工具接口
  --continue-after-partial
                        保留缺口并继续下一时点，已执行日不重做"#,
        ),
        ["memory"] => Some(
            r#"usage: qagent memory [-h]
                     {add,edit,delete,approve,reject,state,export,list,pending}
                     ...

positional arguments:
  {add,edit,delete,approve,reject,state,export,list,pending}

options:
  -h, --help            show this help message and exit"#,
        ),
        ["memory", "add"] => Some(
            r#"usage: qagent memory add [-h]
                         [--category {preference,project,decision,method,constraint,general}]
                         text

positional arguments:
  text

options:
  -h, --help            show this help message and exit
  --category {preference,project,decision,method,constraint,general}"#,
        ),
        ["memory", "edit"] => Some(
            r#"usage: qagent memory edit [-h] id text

positional arguments:
  id
  text

options:
  -h, --help  show this help message and exit"#,
        ),
        ["memory", "delete"] => Some(
            r#"usage: qagent memory delete [-h] id

positional arguments:
  id

options:
  -h, --help  show this help message and exit"#,
        ),
        ["memory", "approve"] => Some(
            r#"usage: qagent memory approve [-h] id

positional arguments:
  id

options:
  -h, --help  show this help message and exit"#,
        ),
        ["memory", "reject"] => Some(
            r#"usage: qagent memory reject [-h] id

positional arguments:
  id

options:
  -h, --help  show this help message and exit"#,
        ),
        ["memory", "state"] => Some(
            r#"usage: qagent memory state [-h] id

positional arguments:
  id

options:
  -h, --help  show this help message and exit"#,
        ),
        ["memory", "export"] => Some(
            r#"usage: qagent memory export [-h] id

positional arguments:
  id

options:
  -h, --help  show this help message and exit"#,
        ),
        ["memory", "list"] => Some(
            r#"usage: qagent memory list [-h]

options:
  -h, --help  show this help message and exit"#,
        ),
        ["memory", "pending"] => Some(
            r#"usage: qagent memory pending [-h]

options:
  -h, --help  show this help message and exit"#,
        ),
        ["paper"] => Some(
            r#"usage: qagent paper [-h] {create,list,status,step,run,export} ...

positional arguments:
  {create,list,status,step,run,export}
    create              从现有数据源建立历史回放账户（请求网络）
    step                手动推进一次虚拟交易日
    run                 由现有受限 Agent 逐日操作虚拟盘（请求模型）
    export              导出已产生的记录，不含未来数据

options:
  -h, --help            show this help message and exit"#,
        ),
        ["paper", "create"] => Some(
            r#"usage: qagent paper create [-h] --start START --end END
                           [--initial-cash INITIAL_CASH]
                           [--source {akshare,tencent}]

options:
  -h, --help            show this help message and exit
  --start START
  --end END
  --initial-cash INITIAL_CASH
  --source {akshare,tencent}
                        明确选择后复权日线来源，不自动切换"#,
        ),
        ["paper", "list"] => Some(
            r#"usage: qagent paper list [-h]

options:
  -h, --help  show this help message and exit"#,
        ),
        ["paper", "status"] => Some(
            r#"usage: qagent paper status [-h] id

positional arguments:
  id

options:
  -h, --help  show this help message and exit"#,
        ),
        ["paper", "step"] => Some(
            r#"usage: qagent paper step [-h] --action {execute,hold} --summary SUMMARY id

positional arguments:
  id

options:
  -h, --help            show this help message and exit
  --action {execute,hold}
  --summary SUMMARY     简短公开决策理由"#,
        ),
        ["paper", "run"] => Some(
            r#"usage: qagent paper run [-h] [--steps STEPS] id

positional arguments:
  id

options:
  -h, --help     show this help message and exit
  --steps STEPS  本次最多生成 1–150 条连续决策记录"#,
        ),
        ["paper", "export"] => Some(
            r#"usage: qagent paper export [-h] [--limit LIMIT] id

positional arguments:
  id

options:
  -h, --help     show this help message and exit
  --limit LIMIT"#,
        ),
        ["plan"] => Some(
            r#"usage: qagent plan [-h] --cash CASH [--position CODE:QUANTITY:AVAILABLE]
                   [--fee-bps FEE_BPS] [--min-fee MIN_FEE]

options:
  -h, --help            show this help message and exit
  --cash CASH
  --position CODE:QUANTITY:AVAILABLE
  --fee-bps FEE_BPS
  --min-fee MIN_FEE"#,
        ),
        ["review"] => Some(
            r#"usage: qagent review [-h] id

positional arguments:
  id

options:
  -h, --help  show this help message and exit"#,
        ),
        ["runs"] => Some(
            r#"usage: qagent runs [-h] {list,show} ...

positional arguments:
  {list,show}

options:
  -h, --help   show this help message and exit"#,
        ),
        ["runs", "list"] => Some(
            r#"usage: qagent runs list [-h]

options:
  -h, --help  show this help message and exit"#,
        ),
        ["runs", "show"] => Some(
            r#"usage: qagent runs show [-h] id

positional arguments:
  id

options:
  -h, --help  show this help message and exit"#,
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_generated_screen_is_reachable_and_nonempty() {
        let paths: &[&[&str]] = &[
            &[],
            &["allocation"],
            &["ask"],
            &["backtest"],
            &["chat"],
            &["doctor"],
            &["episode"],
            &["episode", "create"],
            &["episode", "status"],
            &["episode", "export"],
            &["episode", "assess"],
            &["episode", "run"],
            &["memory"],
            &["memory", "add"],
            &["memory", "edit"],
            &["memory", "delete"],
            &["memory", "approve"],
            &["memory", "reject"],
            &["memory", "state"],
            &["memory", "export"],
            &["memory", "list"],
            &["memory", "pending"],
            &["paper"],
            &["paper", "create"],
            &["paper", "list"],
            &["paper", "status"],
            &["paper", "step"],
            &["paper", "run"],
            &["paper", "export"],
            &["plan"],
            &["review"],
            &["runs"],
            &["runs", "list"],
            &["runs", "show"],
        ];
        for path in paths {
            let text = help_for(path).unwrap_or_else(|| panic!("missing {path:?}"));
            assert!(text.starts_with("usage: qagent"), "{path:?}");
            assert!(!text.ends_with('\n'), "{path:?} trailing newline");
        }
        assert_eq!(help_for(&["paper", "nope"]), None);
        assert_eq!(help_for(&["unknown"]), None);
    }
}
