"""Optional verification of the local demo. No external API key required."""
import os

from openai import OpenAI

client = OpenAI(
    base_url="http://127.0.0.1:8484/v1",
    api_key=os.environ["SERVESHIFTAI_API_TOKEN"],
    max_retries=0,
    timeout=10,
)

models = {item.id for item in client.models.list()}
assert {"demo-chat", "demo-fast"} <= models
messages = [{"role": "user", "content": "Run the synthetic demo."}]
reply = client.chat.completions.create(model="demo-chat", messages=messages)
stream = client.chat.completions.create(model="demo-fast", messages=messages, stream=True)
content = "".join(chunk.choices[0].delta.content or "" for chunk in stream)
assert content == reply.choices[0].message.content == "Synthetic response from the local mock."
print("OK: model listing, aliases, chat and streaming")
