use std::collections::HashMap;

/// Builds a JS bootstrap script injected via `Page.addScriptToEvaluateOnNewDocument`
/// that exposes registered Kotlin `@JavascriptInterface` objects on `window.<iface>.<method>(...)`
/// and forwards calls to Rust via CDP `Runtime.addBinding("__dmanga_js_bridge")`.
pub(crate) fn build_js_interface_shim(js_interfaces: &HashMap<String, Vec<String>>) -> String {
    let mut script = String::from("(function(){\n");
    for (iface, methods) in js_interfaces {
        let iface_json = serde_json::to_string(iface).unwrap_or_else(|_| "\"\"".to_string());
        script.push_str(&format!(
            "window[{iface_json}] = window[{iface_json}] || {{}};\n"
        ));
        for method in methods {
            let method_json =
                serde_json::to_string(method).unwrap_or_else(|_| "\"\"".to_string());
            script.push_str(&format!(
                "window[{iface_json}][{method_json}] = function() {{\n\
                 var args = Array.prototype.slice.call(arguments).map(function(a) {{ return a === undefined || a === null ? '' : String(a); }});\n\
                 if (typeof window.__dmanga_js_bridge === 'function') {{\n\
                   window.__dmanga_js_bridge(JSON.stringify({{ iface: {iface_json}, method: {method_json}, args: args }}));\n\
                 }}\n\
                 }};\n"
            ));
        }
    }
    script.push_str("})();");
    script
}

/// Encodes raw bytes to standard Base64 (used by CDP `Fetch.fulfillRequest` response bodies).
pub(crate) fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_base64_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"<html></html>"), "PGh0bWw+PC9odG1sPg==");
    }
}
