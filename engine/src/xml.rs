// SPDX-License-Identifier: Apache-2.0
//! A small XML reader: elements, attributes and text, enough for the result files of other test tools.
//! No DTDs, no namespaces beyond keeping the prefix in the name.

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
    /// The text directly inside the element, entities resolved.
    pub text: String,
}

impl Node {
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(j) = tail.find(';').filter(|j| *j < 12) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let ent = &tail[1..j];
        let ch = match ent {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => out.push(c),
            None => out.push_str(&tail[..=j]),
        }
        rest = &tail[j + 1..];
    }
    out.push_str(rest);
    out
}

pub fn parse(src: &str) -> Result<Node, String> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut stack: Vec<Node> = vec![Node { name: "#document".into(), ..Default::default() }];
    while i < b.len() {
        if b[i] != b'<' {
            let j = src[i..].find('<').map(|j| i + j).unwrap_or(b.len());
            let t = unescape(&src[i..j]);
            stack.last_mut().unwrap().text.push_str(&t);
            i = j;
            continue;
        }
        let rest = &src[i..];
        if rest.starts_with("<?") {
            i += rest.find("?>").ok_or("unterminated <?")? + 2;
        } else if rest.starts_with("<!--") {
            i += rest.find("-->").ok_or("unterminated comment")? + 3;
        } else if rest.starts_with("<![CDATA[") {
            let j = rest.find("]]>").ok_or("unterminated CDATA")?;
            stack.last_mut().unwrap().text.push_str(&rest[9..j]);
            i += j + 3;
        } else if rest.starts_with("<!") {
            i += rest.find('>').ok_or("unterminated <!")? + 1;
        } else if rest.starts_with("</") {
            let j = rest.find('>').ok_or("unterminated end tag")?;
            let name = rest[2..j].trim();
            let node = stack.pop().ok_or("end tag without start")?;
            if node.name != name {
                return Err(format!("</{name}> closes <{}> at byte {i}", node.name));
            }
            stack.last_mut().ok_or("end tag without start")?.children.push(node);
            i += j + 1;
        } else {
            // A start tag: name, attributes in single or double quotes, maybe self-closing.
            let mut k = i + 1;
            while k < b.len() && !b[k].is_ascii_whitespace() && b[k] != b'>' && b[k] != b'/' {
                k += 1;
            }
            let mut node = Node { name: src[i + 1..k].to_string(), ..Default::default() };
            loop {
                while k < b.len() && b[k].is_ascii_whitespace() {
                    k += 1;
                }
                if k >= b.len() {
                    return Err(format!("unterminated <{}>", node.name));
                }
                if b[k] == b'>' {
                    k += 1;
                    stack.push(node);
                    break;
                }
                if b[k] == b'/' {
                    k += 2;
                    stack.last_mut().unwrap().children.push(node);
                    break;
                }
                let a0 = k;
                while k < b.len() && b[k] != b'=' && !b[k].is_ascii_whitespace() {
                    k += 1;
                }
                let an = src[a0..k].to_string();
                while k < b.len() && (b[k].is_ascii_whitespace() || b[k] == b'=') {
                    k += 1;
                }
                let q = *b.get(k).ok_or("attribute without value")?;
                if q != b'"' && q != b'\'' {
                    return Err(format!("attribute {an} of <{}> without quotes", node.name));
                }
                let end = src[k + 1..].find(q as char).ok_or("unterminated attribute")? + k + 1;
                node.attrs.push((an, unescape(&src[k + 1..end])));
                k = end + 1;
            }
            i = k;
        }
    }
    if stack.len() != 1 {
        return Err(format!("<{}> is not closed", stack.last().unwrap().name));
    }
    let doc = stack.pop().unwrap();
    doc.children.into_iter().next().ok_or_else(|| "no element".to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_elements() {
        let n = super::parse("<?xml version=\"1.0\"?>\n<a x='1' y=\"&lt;2&gt;\"><b/><c>t &amp; u</c><!-- n --></a>").unwrap();
        assert_eq!(n.name, "a");
        assert_eq!(n.attr("y"), Some("<2>"));
        assert_eq!(n.children.len(), 2);
        assert_eq!(n.child("c").unwrap().text, "t & u");
        assert!(super::parse("<a><b></a>").is_err());
    }
}
