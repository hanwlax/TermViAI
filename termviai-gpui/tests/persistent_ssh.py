"""Loopback-only client integration. Pass the Linux Rust lib test executable."""
import getpass
import os
from pathlib import Path
import resource
import shlex
import socket
import subprocess
import sys
import tempfile
import time
import uuid


def run(root, server, tests):
    assert server.is_file()
    listing = subprocess.check_output([tests, '--list'], text=True)
    assert 'session::tests::persistent_openssh_loopback: test' in listing
    binary = root/'.termviai/bin/termviai-server'
    binary.parent.mkdir(parents=True)
    binary.symlink_to(server)
    for name in ('server', 'client'):
        subprocess.run(['ssh-keygen', '-q', '-t', 'ed25519', '-N', '', '-f', root/name], check=True)
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        port = sock.getsockname()[1]
    command = root/'dispatch'
    command.write_text(f"""#!/bin/sh
set -eu
export HOME={shlex.quote(str(root))} SHELL=/bin/sh
export TERMVIAI_SERVER_INSTANCE={uuid.uuid4().hex} TERMVIAI_SERVER_IDLE_SECONDS=2 TERMVIAI_SERVER_SESSIONS=1
case "$(cat "$HOME/mode")" in
  restart-*) export TERMVIAI_SERVER_INSTANCE={uuid.uuid4().hex} TERMVIAI_SERVER_SESSIONS=4 ;;
esac
case "${{SSH_ORIGINAL_COMMAND-}}" in
  *--version*)
    case "$(cat "$HOME/mode")" in
      missing) exit 127 ;;
      old) echo 'termviai-server 0.1 protocol 0'; exit ;;
      slow) sleep 4; exit ;;
      cached-exec) exec "$HOME/.termviai/bin/termviai-server" --version ;;
    esac
    exec /bin/sh -c "$SSH_ORIGINAL_COMMAND" ;;
  *bridge*)
    case "$(cat "$HOME/mode")" in installed|restart-*) ;; *) exit 127 ;; esac
    exec /bin/sh -c "$SSH_ORIGINAL_COMMAND" ;;
  "") echo ordinary-ready; exec /bin/sh -i ;;
  *) exit 1 ;;
esac
""")
    command.chmod(0o700)
    config = root/'sshd.conf'
    config.write_text(f"""ListenAddress 127.0.0.1
Port {port}
HostKey {root}/server
PidFile {root}/pid
AuthorizedKeysFile {root}/client.pub
PasswordAuthentication no
KbdInteractiveAuthentication no
AuthenticationMethods publickey
UsePAM no
DisableForwarding yes
PermitTTY yes
ForceCommand {command}
""")
    sshd = subprocess.Popen(['/usr/sbin/sshd','-D','-e','-f',config])
    try:
        for _ in range(100):
            if (root/'pid').exists():
                break
            assert sshd.poll() is None
            time.sleep(.02)
        for mode in ['missing', 'old', 'slow', 'installed', 'restart-save', 'restart-load', 'cached-exec']:
            print('testing', mode, flush=True)
            (root/'mode').write_text(mode)
            env = dict(os.environ, TERMVIAI_LOOPBACK=str(root), TERMVIAI_PORT=str(port),
                       TERMVIAI_TEST_USER=getpass.getuser())
            before = resource.getrusage(resource.RUSAGE_CHILDREN)
            subprocess.run([tests, '--exact', 'session::tests::persistent_openssh_loopback',
                            '--ignored', '--nocapture'], env=env, check=True, timeout=60)
            if mode == 'cached-exec':
                # Only the client test process was reaped. sshd is still running.
                after = resource.getrusage(resource.RUSAGE_CHILDREN)
                cpu = after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime
                print(f'cached-exec CPU {cpu:.3f}s across 3.75s idle and three commands')
                assert cpu < 0.75, 'idle SSH transport appears to be spinning'
    finally:
        sshd.terminate()
        sshd.wait(5)


if __name__ == '__main__':
    if os.geteuid() == 0:
        raise SystemExit('Run under a non-root account.')
    default = Path(__file__).resolve().parents[3]/'TermViAI-server/target/release/termviai-server'
    server = Path(os.environ.get('TERMVIAI_TEST_SERVER', default)).resolve()
    if not server.is_file():
        raise SystemExit('Set TERMVIAI_TEST_SERVER to the built termviai-server executable.')
    # OpenSSH StrictModes rejects authorized_keys under a world-writable parent.
    with tempfile.TemporaryDirectory(dir=Path.home()) as d:
        run(Path(d), server, sys.argv[1])
