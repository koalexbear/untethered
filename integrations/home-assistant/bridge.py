"""Publish Untethered local state through Home Assistant MQTT discovery."""

import argparse
import asyncio
import json
import logging
import os
from pathlib import Path
import re
import ssl

import aiohttp
import aiomqtt


def discovery(device_id, base):
    device = {"identifiers": [device_id], "name": f"Untethered ({device_id})"}
    for kind, key, name in [
        ("binary_sensor", "in_call", "In call"),
        ("switch", "dnd", "Do Not Disturb"),
    ]:
        config = {
            "device": device,
            "name": name,
            "unique_id": f"{device_id}_{key}",
            "state_topic": f"{base}/{key}",
            "availability": [{"topic": f"{base}/availability"}],
        }
        if key == "dnd":
            config["command_topic"] = f"{base}/dnd/set"
            config["availability"].append({"topic": f"{base}/dnd/availability"})
            config["availability_mode"] = "all"
        yield f"homeassistant/{kind}/{device_id}/{key}/config", config


def endpoint(file):
    data = json.loads(file.read_text())
    port = int(data["port"])
    if not 0 < port < 65536:
        raise ValueError("Invalid local control port")
    return f"http://127.0.0.1:{port}/v1", {"Authorization": f"Bearer {data['token']}"}


class Bridge:
    def __init__(self, mqtt, http, device_id, file):
        self.mqtt = mqtt
        self.http = http
        self.file = file
        self.base = f"untethered/{device_id}"
        self.device_id = device_id
        self.active = None

    async def publish(self, suffix, value):
        await self.mqtt.publish(f"{self.base}/{suffix}", value, qos=1, retain=True)

    async def states(self):
        while True:
            try:
                url, headers = endpoint(self.file)
                async with self.http.get(
                    f"{url}/events", headers=headers, allow_redirects=False
                ) as response:
                    response.raise_for_status()
                    async for line in response.content:
                        if not line.startswith(b"data:"):
                            continue
                        state = json.loads(line[5:])
                        await self.publish("in_call", "ON" if state["in_call"] else "OFF")
                        if state["dnd"] is not None:
                            await self.publish("dnd", "ON" if state["dnd"] else "OFF")
                        available = state["dnd"] is not None and not state["dnd_pending"]
                        await self.publish("dnd/availability", "online" if available else "offline")
                        self.active = (url, headers) if available else None
                        await self.publish("availability", "online")
            except (OSError, aiohttp.ClientError, TimeoutError, ValueError, KeyError) as err:
                logging.debug("Waiting for Untethered: %s", err)
            self.active = None
            await self.publish("availability", "offline")
            await asyncio.sleep(2)

    async def commands(self):
        topic = f"{self.base}/dnd/set"
        await self.mqtt.subscribe(topic, qos=1)
        async for message in self.mqtt.messages:
            if (not self.active or message.retain or message.topic.value != topic
                    or message.payload not in (b"ON", b"OFF")):
                continue
            url, headers = self.active
            try:
                async with self.http.put(
                    f"{url}/controls/dnd", headers=headers,
                    json={"value": message.payload == b"ON"},
                    allow_redirects=False, timeout=aiohttp.ClientTimeout(total=5),
                ) as response:
                    response.raise_for_status()
            except (OSError, aiohttp.ClientError, TimeoutError) as err:
                logging.warning("Do Not Disturb request failed: %s", err)

    async def run(self):
        await self.publish("availability", "offline")
        for topic, config in discovery(self.device_id, self.base):
            await self.mqtt.publish(topic, json.dumps(config), qos=1, retain=True)
        watch = asyncio.create_task(self.states())
        commands = asyncio.create_task(self.commands())
        try:
            done, _ = await asyncio.wait([watch, commands], return_when=asyncio.FIRST_COMPLETED)
            for task in done:
                task.result()
        finally:
            watch.cancel()
            commands.cancel()
            await asyncio.gather(watch, commands, return_exceptions=True)
            await self.publish("availability", "offline")


async def run(args):
    device_id = f"untethered_{args.id}"
    will = aiomqtt.Will(f"untethered/{device_id}/availability", "offline", qos=1, retain=True)
    tls = ssl.create_default_context(cafile=args.ca) if args.tls or args.ca else None
    timeout = aiohttp.ClientTimeout(total=None, sock_connect=2, sock_read=35)
    async with aiohttp.ClientSession(timeout=timeout) as http:
        while True:
            try:
                async with aiomqtt.Client(
                    args.broker, port=args.port or (8883 if tls else 1883),
                    identifier=device_id, username=os.getenv("MQTT_USERNAME"),
                    password=os.getenv("MQTT_PASSWORD"), tls_context=tls, will=will,
                ) as mqtt:
                    await Bridge(mqtt, http, device_id, args.file).run()
            except aiomqtt.MqttError as err:
                logging.warning("MQTT disconnected: %s", err)
            await asyncio.sleep(2)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--broker", required=True, help="MQTT broker hostname")
    parser.add_argument("--port", type=int)
    parser.add_argument("--tls", action="store_true", help="Use verified TLS")
    parser.add_argument("--ca", help="Custom CA certificate file; implies --tls")
    parser.add_argument("--id", required=True, help="Stable, unique name for this desktop profile")
    parser.add_argument("--file", type=Path, required=True, help="Path to control-v1.json")
    args = parser.parse_args()
    if not re.fullmatch(r"[a-z0-9_-]+", args.id):
        parser.error("--id accepts lowercase letters, digits, hyphens and underscores")
    try:
        asyncio.run(run(args))
    except KeyboardInterrupt:
        pass
