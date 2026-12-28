//! The names the app accepts from its own window, with the same rules as the
//! ipvp core (records.go isValidLabel): nothing else reaches an `ipvp` argument
//! or a window URL.

/// A service label: 1-63 of a-z, 0-9 and '-', not starting or ending with '-'.
pub fn label(s: &str) -> Result<String, String> {
  let s = s.trim().to_lowercase();
  let ok = !s.is_empty()
    && s.len() <= 63
    && !s.starts_with('-')
    && !s.ends_with('-')
    && s
      .bytes()
      .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
  if ok {
    Ok(s)
  } else {
    Err("a service name uses a-z, 0-9 and '-', at most 63 characters".into())
  }
}

/// A zone_id: 16 characters of the lowercase base32 alphabet (a-z, 2-7).
/// A zone_id: 16 characters of base32.
pub fn zone(s: &str) -> bool {
  s.len() == 16 && s.bytes().all(|c| c.is_ascii_lowercase() || (b'2'..=b'7').contains(&c))
}

/// A name to open: labels ending in a zone_id, with or without the `.ipvp`
/// suffix and an `http://` prefix a user may paste. A delegation chain has at
/// most 4 hops, so a name has at most 5 labels before the zone_id. Returns the
/// bare name.
pub fn service_name(s: &str) -> Result<String, String> {
  let mut s = s.trim().to_lowercase();
  for prefix in ["http://", "ipvp://"] {
    if let Some(rest) = s.strip_prefix(prefix) {
      s = rest.to_string();
    }
  }
  let s = s.trim_end_matches('/');
  let s = s.strip_suffix(".ipvp").unwrap_or(s);
  let parts: Vec<&str> = s.split('.').collect();
  let bad = || Err(format!("{s:?} is not an ipvp name such as web.<zone_id>"));
  let Some((z, labels)) = parts.split_last() else {
    return bad();
  };
  if labels.is_empty() || labels.len() > 5 || !zone(z) || labels.iter().any(|l| label(l).is_err()) {
    return bad();
  }
  Ok(s.to_string())
}

/// A TCP port of this machine to share.
pub fn port(n: u32) -> Result<u16, String> {
  match u16::try_from(n) {
    Ok(p) if p > 0 => Ok(p),
    _ => Err("a port is a number from 1 to 65535".into()),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn labels_follow_the_core_rules() {
    assert_eq!(label(" Web ").unwrap(), "web");
    assert_eq!(label("my-app2").unwrap(), "my-app2");
    for bad in ["", "-web", "web-", "we b", "web.x", "wéb", "--service", &"a".repeat(64)] {
      assert!(label(bad).is_err(), "{bad:?} passed");
    }
  }

  #[test]
  fn names_to_open_end_in_a_zone_id() {
    let z = "ojfvj6nijf7ehpe2";
    for good in [
      format!("web.{z}"),
      format!("web.{z}.ipvp"),
      format!("http://web.{z}.ipvp/"),
      format!("ipvp://api.web.{z}"),
      format!("a.b.c.d.e.{z}"),
    ] {
      assert!(service_name(&good).is_ok(), "{good:?} refused");
    }
    assert_eq!(
      service_name(&format!("http://WEB.{z}.ipvp/")).unwrap(),
      format!("web.{z}")
    );
    for bad in [
      z.to_string(),
      format!("web.{z}x"),
      "web.example.com".to_string(),
      format!("web.{}", "ojfvj6nijf7ehpe1"),
      format!("we/b.{z}"),
      format!("web.{z}/../x"),
      format!("a.b.c.d.e.f.{z}"),
      format!("web.{z}@evil.com"),
    ] {
      assert!(service_name(&bad).is_err(), "{bad:?} passed");
    }
  }

  #[test]
  fn ports_are_1_to_65535() {
    assert_eq!(port(3000).unwrap(), 3000);
    for bad in [0, 65536, u32::MAX] {
      assert!(port(bad).is_err());
    }
  }
}
