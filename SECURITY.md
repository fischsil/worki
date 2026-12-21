# Security

worki runs coding agents with access to your code, your secrets and, through isolation, parts of
your machine. A bug that lets an agent leave its isolation, read a secret it should not see, or
write to `.git` config or hooks is a security problem.

## Report a vulnerability

Do not open a public issue. Report it privately on GitHub: open the
[Security tab](https://github.com/fischsil/worki/security) and click **Report a vulnerability**.

Include the worki version, your OS, the isolation backend and the steps to reproduce. You get an
answer within a week.

## Supported versions

Only the latest release gets security fixes. worki updates itself, so update before you report.
