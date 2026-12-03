"""The Python counterpart of crates/p-lace/src/bin/place-dummy-adapter.rs: an adapter with no target, written with
p_ermit. It also shows how an adapter in Python is written. It keeps no call log.

Its settings in the configuration: `state_dir`, a directory it reads what to report from: `<resource>.in_use` (the file
is there), `<resource>.foreign` (a login seen on the target), `<resource>.differs` (how the target is not as asked),
`reconcile.exit` (the code `reconcile` ends with: 1 or 2, anything else a failure).
"""

import pathlib
import sys

import p_ermit
from p_ermit import adapter, text

RATING = {"exposure": "internal", "damage": "none", "disruption": "none"}
NOTHING = {"type": "object", "properties": {}, "additionalProperties": False}


def action(name, title, requires, result, params=NOTHING, rating=RATING, **more):
    return {"name": name, "title": title, "requires": requires, "params": params, "result": result,
            "rating": rating, **more}


DESCRIPTION = {
    "schema_version": 1,
    "capability": "dummy",
    "settings": {"type": "object",
                 "properties": {"label": {"type": "string", "minLength": 1},
                                "accounts": {"type": "array", "items": {"type": "string"}},
                                "sessions": {"type": "array", "items": {"type": "string"}}},
                 "required": ["label"], "additionalProperties": False},
    "status": [
        {"name": "ready", "title": "Ready", "type": "bool"},
        {"name": "message", "title": "Message", "type": "text"},
        {"name": "count", "title": "Reservations", "type": "number"},
        {"name": "since", "title": "Held since", "type": "timestamp"},
        {"name": "page", "title": "Page", "type": "url"},
        {"name": "mode", "title": "Mode", "type": "enum", "values": ["idle", "busy"]},
    ],
    "actions": [
        action("ping", "Ping", "holder-or-sharee", "text",
               {"type": "object", "properties": {"note": {"type": "string", "maxLength": 100}},
                "additionalProperties": False},
               params_order=["note"]),
        action("open", "Open", "holder", "url"),
        action("link", "New link", "holder-or-sharee", "secret-url", confirm="Make a new link?",
               rating={"exposure": "secret", "damage": "none", "disruption": "none"}),
        action("reset", "Reset", "admin", "none",
               rating={"exposure": "open", "damage": "recoverable", "disruption": "brief"}),
        action("share account", "Use a shared account", "reserve-group", "none",
               {"type": "object", "properties": {"as": {"enum": ["shared01", "shared02"]}},
                "required": ["as"], "additionalProperties": False}),
        action("start", "Start", "holder-or-sharee", "none",
               {"type": "object",
                "properties": {"as": {"type": "string"}, "session": {"type": "string"}, "by": {"type": "string"}},
                "required": ["as"], "additionalProperties": False},
               choices={"as": [{"from": "holder"}, {"from": "settings", "pointer": "/accounts"}],
                        "session": [{"from": "settings", "pointer": "/sessions"}],
                        "by": [{"from": "caller"}]}),
    ],
    "events": ["reserved", "released", "handed-over"],
}


def read(config, name):
    try:
        return (pathlib.Path(config["state_dir"]) / name).read_text().strip()
    except FileNotFoundError:
        return None


def status(call):
    resource, reservations = call.resource, call.reservations
    # Text from a target is escaped by the adapter before it answers.
    foreign = read(call.config, resource["id"] + ".foreign")
    differs = read(call.config, resource["id"] + ".differs")
    adapter.answer({
        "fields": {
            "ready": True,
            "message": text.escape(resource["settings"]["label"]).text,
            "count": len(reservations),
            "since": reservations[0]["since"] if reservations else None,
            "page": "https://dummy.invalid/" + resource["id"],
            "mode": "busy" if read(call.config, resource["id"] + ".in_use") is not None else "idle",
        },
        "in_use": read(call.config, resource["id"] + ".in_use") is not None,
        "foreign_holder": text.escape(foreign).text if foreign else None,
        "differs": text.escape(differs).text if differs else None,
    })


def act(call):
    # The core has checked; an adapter checks again what it relies on.
    try:
        adapter.check_params(DESCRIPTION, call)
    except p_ermit.Error as e:
        adapter.refuse(text.escape(str(e)).text)
    where = call.resource["id"]
    if call.action == "ping":
        adapter.answer({"result": text.escape("pong " + call.params.get("note", "")).text})
    if call.action == "open":
        adapter.answer({"result": "https://dummy.invalid/open/" + where})
    if call.action == "link":
        # No secret: there is nothing it opens.
        adapter.answer({"result": f"https://dummy.invalid/link/{where}#not-a-real-token"})
    if call.action in ("reset", "start"):
        adapter.answer({"result": None})
    if call.action == "share account":
        adapter.answer({"result": None, "reservation_logins": [call.params["as"]]})
    adapter.refuse("no such action")


def reconcile(call):
    ending = read(call.config, "reconcile.exit")
    if ending is None:
        adapter.answer({})
    if ending == "1":
        adapter.refuse("the dummy refuses")
    if ending == "2":
        adapter.unreachable("the dummy is away")
    raise RuntimeError("the dummy fails")


def main():
    call = adapter.read_call(sys.argv, sys.stdin)
    if call.verb == "describe":
        adapter.answer(DESCRIPTION)
    {"status": status, "act": act, "reconcile": reconcile}[call.verb](call)


if __name__ == "__main__":
    main()
