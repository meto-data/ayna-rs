"""Read-only check against a running mirror: python3 tests/transport-smoke.py.

Exercises the actual multiplexed Socket.IO polling transport. Prints timings
and item counts only; never prints student details, tokens or message content.
"""
import json
import time
import urllib.request

BASE = 'http://127.0.0.1:8080/socket.io/?transport=polling&EIO=4'
REQUESTS = [
    ('MMM-DEU-Sakai', 'FETCH_SAKAI_ASSIGNMENTS', 'SAKAI_ASSIGNMENTS_DATA'),
    ('MMM-DEU-Schedule', 'REFRESH_SCHEDULE', 'DEU_SCHEDULE_DATA'),
    ('MMM-DEU-Sensor', 'FETCH_SENSOR_DATA', 'SENSOR_DATA'),
    ('MMM-DEU-IIBF', 'FETCH_IIBF_NEWS', 'IIBF_NEWS_DATA'),
    ('MMM-DEU-Cafeteria', 'FETCH_CAFETERIA_MENU', 'CAFETERIA_MENU_DATA'),
    ('MMM-DEU-Grades', 'FETCH_GRADES_DATA', 'GRADES_DATA'),
    ('MMM-DEU-Commute', 'FETCH_COMMUTE_STATUS', 'COMMUTE_STATUS_DATA'),
    ('MMM-DEU-Exams', 'REFRESH_EXAMS', 'DEU_EXAMS_DATA'),
    ('MMM-DEU-Mail', 'FETCH_MAIL_DATA', 'MAIL_DATA'),
]


def request(url, payload=None):
    data = None if payload is None else payload.encode()
    req = urllib.request.Request(url, data=data)
    with urllib.request.urlopen(req, timeout=30) as response:
        return response.read().decode()


def main():
    sid = json.loads(request(BASE)[1:])['sid']
    url = BASE + '&sid=' + sid
    try:
        request(url, '\x1e'.join('40/' + ns + ',' for ns, _, _ in REQUESTS))
        request(url)  # namespace CONNECT acknowledgements
        started = time.monotonic()
        ack = request(url, '\x1e'.join(
            '42/' + ns + ',' + json.dumps([event, {}]) for ns, event, _ in REQUESTS
        ))
        elapsed = time.monotonic() - started
        print(json.dumps({'post_ack_seconds': round(elapsed, 3), 'ack': ack}), flush=True)
        assert ack == 'ok' and elapsed < 1, 'slow card is blocking the shared POST'
        pending = {response for _, _, response in REQUESTS}
        while pending and time.monotonic() - started < 65:
            for packet in request(url).split('\x1e'):
                if not packet.startswith('42'):
                    continue
                event, data = json.loads(packet[packet.index('['):])[:2]
                if event not in pending:
                    continue
                pending.remove(event)
                counts = {k: len(v) for k, v in data.items() if isinstance(v, list)}
                if 'days' in data:
                    counts['courses'] = sum(len(day.get('courses', [])) for day in data['days'])
                print(json.dumps({
                    'event': event, 'seconds': round(time.monotonic() - started, 3),
                    'success': data.get('success'), 'counts': counts
                }), flush=True)
        assert not pending, f'missing responses: {sorted(pending)}'
    finally:
        request(url, '1')  # close only this diagnostic Engine.IO session


if __name__ == '__main__':
    main()
