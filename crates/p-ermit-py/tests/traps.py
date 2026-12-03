"""What p_ermit must refuse, and what it must hand through unchanged. Run by tests/python.rs with a directory for its
files; it must end with code 0 and nothing on standard output: no refused answer is written."""

import io
import json as stdlib_json
import os
import pathlib
import sys

import p_ermit
import p_ermit.adapter
import p_ermit.json
import p_ermit.settings
import p_ermit.text


def refused(call, *arguments, naming=""):
    try:
        call(*arguments)
    except p_ermit.Error as e:
        assert naming in str(e), f"{call.__name__}: {e} does not name {naming!r}"
        assert "SECRET" not in str(e), f"{call.__name__} repeats a value: {e}"
    else:
        raise AssertionError(f"{call.__name__}{arguments!r} is not refused")


def text_rule():
    refused(p_ermit.text.check, "SECRET‮", naming="bidirectional")
    escaped = p_ermit.text.escape("a‮\\")
    assert (escaped.text, str(escaped), escaped.flagged) == ("a\\u{202e}\\\\", "a\\u{202e}\\\\", 1)
    assert p_ermit.text.unescape(escaped.text) == "a‮\\"
    assert p_ermit.text.unescape("\\q") is None
    assert p_ermit.text.escape_bytes(b"\xff").text == "\\x{ff}"
    clipped = p_ermit.text.escape_clipped("abc\n", 4)
    assert (clipped.text, clipped.clipped, clipped.full_len) == ("abc", True, 4)


def strict_json():
    document = '{"a": [1, -2, 18446744073709551615, 0.1, true, null, "x"], "b": {}}'
    assert p_ermit.json.loads(document) == stdlib_json.loads(document)
    assert p_ermit.json.loads(document.encode()) == stdlib_json.loads(document)
    for read in (p_ermit.json.loads, p_ermit.json.check):
        refused(read, '{"a": {"b": "SECRET", "b": 2}}', naming="a.b")
        refused(read, b'{"a": 18446744073709551616}', naming="column 7")
        refused(read, "[0.1000000000000000000001]", naming="exactly")


def settings(directory):
    path = directory / "token"
    path.write_bytes(b'{"k": 1}')
    path.chmod(0o600)
    assert p_ermit.settings.read_secret(path) == b'{"k": 1}'
    assert p_ermit.settings.read_checked(str(path), 100) == b'{"k": 1}'
    assert p_ermit.settings.read_json(path, 100) == {"k": 1}
    refused(p_ermit.settings.read_checked, path, 3, naming="larger than the limit")
    path.chmod(0o640)
    assert p_ermit.settings.read_checked(path, 100) == b'{"k": 1}'
    refused(p_ermit.settings.read_secret, path, naming="chmod 600")
    refused(p_ermit.settings.read_secret_optional, path, naming="chmod 600")
    path.chmod(0o620)
    refused(p_ermit.settings.read_json, path, 100, naming="chmod 600")
    assert p_ermit.settings.read_secret_optional(directory / "absent") is None


def calls():
    def read(raw, verb="describe"):
        return p_ermit.adapter.read_call(["adapter", verb], io.BytesIO(raw))

    call = read(b'{"schema_version": 1, "config": {"n": 7}}')
    assert (call.verb, call.config, call.resource, call.params) == ("describe", {"n": 7}, None, None)
    refused(read, b'{"schema_version": 2, "config": {}}', naming="schema_version")
    refused(read, b'{"schema_version": 1, "config": {"k": "SECRET", "k": 2}}', naming="config.k")
    refused(read, b'{"schema_version": 1, "config": {"n": 18446744073709551616}}', naming="exactly")
    refused(read, b'{"schema_version": 1, "config": {}}', "fly", naming="verb")
    refused(read, b" " * (4 * 1024 * 1024 + 1), naming="too large")


def parameters():
    rating = {"exposure": "internal", "damage": "none", "disruption": "none"}
    schema = {"type": "object", "properties": {"n": {"type": "integer"}}, "additionalProperties": False}
    describe = {"schema_version": 1, "capability": "x", "settings": {"type": "object"},
                "actions": [{"name": "go", "title": "Go", "requires": "holder", "params": schema,
                             "result": "none", "rating": rating}]}
    check = p_ermit.adapter.check_params

    def call(params, action="go"):
        resource = {"id": "ws01", "kind": "k", "name": "ws01", "labels": {}, "attributes": {}, "settings": {}}
        caller = {"login": "alice", "name": "", "mail": "", "groups": []}
        raw = stdlib_json.dumps({"schema_version": 1, "config": {}, "resource": resource, "reservations": [],
                                 "action": action, "params": params, "caller": caller})
        return p_ermit.adapter.read_call(["adapter", "act"], io.BytesIO(raw.encode()))

    check(describe, call({"n": 1}))
    refused(check, describe, call({"n": "SECRET"}), naming="params/n")
    refused(check, describe, call({"m": 1}), naming="additionalProperties")
    refused(check, describe, call({}, "stop"), naming="action")
    described = p_ermit.adapter.read_call(["adapter", "describe"], io.BytesIO(b'{"schema_version": 1, "config": {}}'))
    refused(check, describe, described, naming="no act")


def answers():
    """Nothing of these is written: standard output stays empty, which tests/python.rs sees."""
    answer = p_ermit.adapter.answer
    refused(answer, {"fields": {"who": ["ok", "SECRET\x1b"]}}, naming="$.fields.who[1]")
    refused(answer, {"k\n": 1}, naming="$.k\\u{a}")
    refused(answer, {"result": os.fsdecode(b"\xff")}, naming="$.result")
    refused(answer, {"n": 2**64}, naming="$.n")
    refused(answer, {"n": float("nan")}, naming="$.n")
    refused(answer, {1: "x"}, naming="$")
    loop = []
    loop.append(loop)
    refused(answer, {"loop": loop}, naming="too deep")
    refused(answer, ["no object"], naming="not an object")
    refused(p_ermit.adapter.refuse, "SECRET ", naming="$.message")
    refused(p_ermit.adapter.unreachable, "SECRET\r", naming="$.message")


def main():
    text_rule()
    strict_json()
    settings(pathlib.Path(sys.argv[1]))
    calls()
    parameters()
    answers()


main()
