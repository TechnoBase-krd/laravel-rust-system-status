use crate::config::{Critical, RequestRule};

/// Secrets, backups and tools that this application never serves.
#[rustfmt::skip]
const PATHS: &[&str] = &[
    ".env", ".env.*", "*/.env", "*/.env.*", "env", "*.env", ".git", ".git/*", "*/.git/*", ".gitlab-ci.yml",
    ".svn*", ".hg*", ".bzr*", ".ds_store", "*/.ds_store", ".htaccess", ".htpasswd", "web.config", ".npmrc",
    ".dockerenv", "docker-compose.y*ml", "dockerfile", ".aws/*", ".ssh/*", "id_rsa*", ".bash_history",
    ".kube/*", ".s3cfg", ".vscode/*", ".idea/*", "composer.json", "composer.lock", "package.json", "config.php",
    "config.y*ml", "config/database.php", "storage/*.key", "oauth-private.key", "secrets.*", ".git-credentials",
    "storage/logs/*", "*/laravel.log", "laravel.log", "vendor/*", "_ignition/*", "telescope/telescope-api/*",
    "artisan", "server.php", "bootstrap/cache/*", "*.sql", "*.sql.*", "*.bak", "*.backup", "*.old", "*.orig",
    "*.swp", "*~", "dump.*", "db.*", "database.*", "*.tar", "*.tar.gz", "*.tgz", "*.7z", "www.zip", "site.zip",
    "backup.zip", "html.zip", "public.zip", "wp-admin*", "wp-login.php", "wp-content/*", "wp-includes/*",
    "wp-json/*", "wp-config*", "*/wp-admin/*", "*/wp-includes/*", "*/wp-login.php", "wordpress/*", "wp/*",
    "xmlrpc.php", "phpmyadmin*", "*/phpmyadmin*", "pma", "pma/*", "myadmin*", "mysqladmin*", "dbadmin*",
    "adminer*", "sqlitemanager*", "phppgadmin*", "webdav*", "phpinfo*", "info.php", "test.php", "shell*.php",
    "cmd.php", "c99*.php", "r57*.php", "wso*.php", "alfa*.php", "eval-stdin.php", "*/eval-stdin.php",
    "vendor/phpunit/*", "*.asp", "*.aspx", "*.jsp", "*.cgi", "*.pl", "cgi-bin/*", "boaform/*", "gponform/*",
    "hnap1*", "setup.cgi", "manager/html*", "jmx-console*", "invoker/*", "solr/*", "struts*", "actuator*",
    "druid/*", "nacos/*", "geoserver/*", "owa/*", "ecp/*", "autodiscover/*", "remote/login*", "dana-na/*",
    "global-protect/*", "_profiler*", "elmah.axd", "trace.axd", "server-status", "server-info",
    "debug/default/view*", "latest/meta-data*", "computemetadata/*",
];

/// SQL injection, scripts, path traversal, command and template injection.
#[rustfmt::skip]
const PAYLOADS: &[&str] = &[
    "union select", "union all select", "union/**/select", "/**/", " or 1=1", "' or '1'='1", "\" or \"1\"=\"1",
    "' or 1=1", "sleep(", "benchmark(", "waitfor delay", "pg_sleep", "information_schema", "load_file(",
    "into outfile", "xp_cmdshell", "@@version", "<script", "</script", "javascript:", "onerror=", "onload=",
    "onmouseover=", "<svg", "<iframe", "document.cookie", "alert(", "prompt(", "../", "..\\", "/etc/passwd",
    "/etc/shadow", "win.ini", "boot.ini", "/proc/self/", "php://", "file://", "data://text", "expect://",
    "phar://", "zip://", "gopher://", "dict://", "base64_decode(", "eval(", "assert(", "system(", "shell_exec(",
    "passthru(", "popen(", "proc_open(", "cmd.exe", "/bin/sh", "/bin/bash", ";wget ", "|wget ", ";curl ",
    "|curl ", "$(", "`id`", ";id;", "|id|", "${jndi:", "${${", "{{7*7}}", "${7*7}", "<%= 7*7", "#{7*7}",
    "<?php", "\0", "169.254.169.254", "metadata.google.internal", "100.100.100.200",
];

/// Attack and scanning tools, by their User-Agent.
#[rustfmt::skip]
const TOOLS: &[&str] = &[
    "sqlmap", "nikto", "nmap", "masscan", "zgrab", "nuclei", "wpscan", "dirbuster", "gobuster", "feroxbuster",
    "ffuf", "wfuzz", "dirsearch", "acunetix", "nessus", "openvas", "netsparker", "burpcollaborator", "arachni",
    "w3af", "skipfish", "whatweb", "jaeles", "xsstrike", "commix", "hydra", "zmeu", "morfeus", "censysinspect",
    "l9explore", "fuzz faster", "nimbostratus",
];

/// The rules that are on from the start. Each has its own switch in the environment.
pub fn defaults(on: &dyn Fn(&str, bool) -> bool) -> Vec<RequestRule> {
    let rule = |name: &str, max: i64, max_total: i64, minutes: i64| RequestRule {
        name: name.into(),
        enabled: on(&format!("SYSTEM_STATUS_SECURITY_{}", name.to_uppercase()), true),
        max,
        max_total,
        minutes,
        ..RequestRule::default()
    };
    let all = |values: &[&str]| values.iter().map(|value| (*value).to_owned()).collect();

    vec![
        RequestRule {
            statuses: vec![401, 403, 419],
            ..rule("auth_errors", 30, 500, 5)
        },
        RequestRule {
            statuses: vec![429],
            ..rule("rate_limited", 50, 0, 5)
        },
        RequestRule {
            paths: all(PATHS),
            critical: Some(Critical {
                statuses: vec![200, 206],
                not_html: true,
            }),
            ..rule("scanner", 3, 300, 10)
        },
        RequestRule {
            contains: all(PAYLOADS),
            critical: Some(Critical {
                statuses: vec![500],
                not_html: false,
            }),
            ..rule("injection", 2, 100, 10)
        },
        RequestRule {
            user_agents: all(TOOLS),
            ..rule("scanner_tools", 1, 0, 10)
        },
        RequestRule {
            statuses: vec![404],
            ..rule("not_found", 100, 5_000, 5)
        },
    ]
}
