# Security

Report suspected vulnerabilities privately using [GitHub private vulnerability reporting](https://github.com/DominicBoettger/besenrein/security/advisories/new). Include the affected version, expected impact and a minimal, sanitized reproduction. Keep device addresses, captures, credentials and reproduction details out of public issues.

Keep the production signing key offline. Build verification uses the public key. Tests generate disposable keys in temporary directories. Treat a compromised signing key as an incident and suspend updates until the owner distributes a new trust anchor through a trusted channel.
