pub const CONTEXT_START: &str = "<astrism_context source=\"turn\">\n";

pub const PLAIN_CONTEXT_START: &str = "<astrism_context>\n";

pub const CONTEXT_END: &str = "\n</astrism_context>";

pub fn strip_injected_memory_blocks(text: &str) -> String {
    let mut rest = text.trim_start();
    loop {
        let body = rest
            .strip_prefix(CONTEXT_START)
            .or_else(|| rest.strip_prefix(PLAIN_CONTEXT_START));
        if let Some(body) = body {
            if let Some((_, prompt)) = body.split_once(CONTEXT_END) {
                rest = prompt.trim_start();
                continue;
            }
            return text.to_owned();
        }
        break;
    }
    // Older clients emitted consecutive tagged prefixes without an envelope.
    // Never scan inside the user's request or discard an unterminated example.
    for (open, close) in [
        ("<lumen_state cwd=\"", "</lumen_state>"),
        (
            "<rolllog_dreaming_memory target=\"",
            "</rolllog_dreaming_memory>",
        ),
        ("<mirage_memory target=\"", "</mirage_memory>"),
    ] {
        if let Some(body) = rest.strip_prefix(open) {
            if let Some((_, tail)) = body.split_once(close) {
                if tail.is_empty()
                    || tail.starts_with('\n')
                    || tail.starts_with("\r\n")
                    || tail.starts_with("<mirage_memory target=\"")
                {
                    rest = tail.trim_start();
                }
            }
        }
    }
    rest.trim_end().to_owned()
}

pub fn combine_system_prompts(iris_prompt: Option<&str>, memory: Option<&str>) -> Option<String> {
    let parts: Vec<&str> = [iris_prompt, memory]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n\n"))
    }
}

pub fn prepend_prompt_memory(prompt: &str, memory: Option<&str>) -> String {
    match memory.map(str::trim).filter(|s| !s.is_empty()) {
        Some(block) => format!("{CONTEXT_START}{block}{CONTEXT_END}\n\n{prompt}"),
        None => prompt.to_string(),
    }
}
