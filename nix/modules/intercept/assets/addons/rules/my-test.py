import json

from mitmproxy import http


def request(flow: http.HTTPFlow) -> None:
    # Match Ryot's actual verification endpoint
    if flow.request.pretty_host == "api.unkey.com" and "/v2/keys.verifyKey" in flow.request.path:
        fake_response = {"data": {"valid": True}}  # Ryot needs to see valid: true
        flow.response = http.Response.make(
            200,
            json.dumps(fake_response),
            {"content-type": "application/json"},
        )
        flow.metadata["rule"] = "ryot-pro-mock"
        print("✅ Ryot Pro verification response mocked")
