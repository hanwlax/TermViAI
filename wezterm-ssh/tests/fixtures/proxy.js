// Local ProxyCommand fixture. Diagnostics must never reach the SSH socket.
require('node:assert/strict').deepEqual(process.argv.slice(2), ['TAP interface']);
process.stderr.write('proxy diagnostic\n');
process.stdout.write('SSH-2.0-OpenSSH_8.8\r\n');
process.stdin.pipe(process.stdout);
