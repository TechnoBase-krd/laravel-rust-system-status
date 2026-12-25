use std::fs;

use laravel::console::{Console, command};

use crate::support::files;

const SKILL: &str = include_str!("../../resources/claude/SKILL.md");
const OWN: &str = "\n## This application";

/// Install the skill that teaches Claude Code how the status page works here.
#[command("status:skill")]
async fn skill(
    /// The folder of the skills.
    #[arg(long, default_value = ".claude/skills")]
    path: String,
    /// Replace an older copy. Its section "This application" stays.
    #[arg(long)]
    force: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let file = files::absolute(&path).join("system-status/SKILL.md");
    let old = fs::read_to_string(&file).ok();
    if old.is_some() && !force {
        console.error(format!("{} exists. Update it with `--force`.", file.display()));
        return Ok(1);
    }

    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(&file, renewed(old.as_deref()))?;
    console.info(format!("Written to {}.", file.display()));

    Ok(0)
}

/// The skill of this version, with what the application wrote about itself.
fn renewed(old: Option<&str>) -> String {
    let own = old.and_then(|old| old.find(OWN).map(|start| &old[start..]));
    match (SKILL.find(OWN), own) {
        (Some(start), Some(own)) => format!("{}{own}", &SKILL[..start]),
        _ => SKILL.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{OWN, SKILL, renewed};

    #[test]
    fn the_notes_of_the_application_stay() {
        assert!(SKILL.contains(OWN));
        assert_eq!(renewed(None), SKILL);

        let new = renewed(Some("old guidance\n## This application\n\nOur probes."));
        assert!(new.ends_with("## This application\n\nOur probes."));
        assert!(!new.contains("old guidance"));
    }
}
