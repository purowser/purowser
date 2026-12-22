"""A stand-in MCP server over stdio for the client's tests: a few tools, a list that changes, a slow call."""
import json
import sys
import threading
import time

extra = False
write = threading.Lock()


def send(message):
    with write:
        sys.stdout.write(json.dumps(message) + "\n")
        sys.stdout.flush()


def tools():
    listed = [
        {"name": "echo", "description": "Says it back", "inputSchema": {"type": "object", "properties": {
            "text": {"type": "string"}, "wait": {"type": "number"}}, "required": ["text"]}},
        {"name": "fail", "description": "Refuses", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "picture", "description": "A picture", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "more_tools", "description": "Turns on more", "inputSchema": {"type": "object", "properties": {}}},
    ]
    if extra:
        listed.insert(3, {"name": "extra", "description": "Came on later",
                          "inputSchema": {"type": "object", "properties": {}}})
    return listed


def call(ident, name, arguments):
    global extra
    text = lambda t, error=False: {"content": [{"type": "text", "text": t}], "isError": error}
    if name == "echo":
        time.sleep(arguments.get("wait") or 0)
        result = text(arguments["text"])
    elif name == "fail":
        result = text("refused: do the other thing", True)
    elif name == "picture":
        result = {"content": [{"type": "text", "text": "a dot"},
                              {"type": "image", "data": "aGk=", "mimeType": "image/png"}], "isError": False}
    elif name == "more_tools":
        extra = True
        result = text("on now: extra")
    elif name == "extra" and extra:
        result = text("extra ran")
    else:
        send({"jsonrpc": "2.0", "id": ident, "error": {"code": -32602, "message": f"unknown tool: {name}"}})
        return
    send({"jsonrpc": "2.0", "id": ident, "result": result})
    if name == "more_tools":
        send({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"})


for line in sys.stdin:
    message = json.loads(line)
    method, ident, params = message.get("method"), message.get("id"), message.get("params") or {}
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": ident, "result": {
            "protocolVersion": params.get("protocolVersion"), "capabilities": {"tools": {"listChanged": True}},
            "serverInfo": {"name": "fake", "version": "1"},
            "instructions": None if "--quiet" in sys.argv else "Fake instructions."}})
    elif method == "tools/list":
        send({"jsonrpc": "2.0", "id": ident, "result": {"tools": tools()}})
    elif method == "tools/call":
        threading.Thread(target=call, args=(ident, params.get("name"), params.get("arguments") or {})).start()
    elif ident is not None:
        send({"jsonrpc": "2.0", "id": ident, "error": {"code": -32601, "message": "no such method"}})
