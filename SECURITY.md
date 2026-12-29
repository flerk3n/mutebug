# Security

Please report security problems privately: on the [Security tab](https://github.com/flerk3n/mutebug/security), choose "Report a vulnerability". Don't open a public issue for them.

Only the latest version gets fixes.

## What to expect from MuteBug

- It runs your project's own tests on your computer, with small changes to the code. Use it only on projects whose tests you would run anyway.
- It doesn't send your code, results or usage data anywhere.
- It doesn't edit your files. In JavaScript projects it puts its helper files in `node_modules/.mutebug`.
- The GitHub Action runs the code of the pull request, as your tests do. Don't use it with `pull_request_target`.
