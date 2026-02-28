# Gesture Protocol v1

All messages are JSON and follow:

```json
{
  "version": 1,
  "timestamp": 1712345678.123,
  "type": "event_type",
  "data": {}
}
```

## Envelope Fields

- `version`: integer protocol version (must be `1` for v1)
- `timestamp`: sender-side unix seconds with fractional precision
- `type`: event discriminator
- `data`: event payload object (or omitted for empty payload events)

## Event Types

### `cursor_move`

```json
{
  "version": 1,
  "timestamp": 1712345678.123,
  "type": "cursor_move",
  "data": {
    "x": 0.45,
    "y": 0.22,
    "z": 0.10,
    "confidence": 0.98
  }
}
```

### `pinch_start`

```json
{
  "version": 1,
  "timestamp": 1712345678.123,
  "type": "pinch_start",
  "data": {
    "hand": "left",
    "strength": 0.91
  }
}
```

### `pinch_end`

```json
{
  "version": 1,
  "timestamp": 1712345678.123,
  "type": "pinch_end",
  "data": {
    "hand": "right"
  }
}
```

### `two_hand_scale`

```json
{
  "version": 1,
  "timestamp": 1712345678.123,
  "type": "two_hand_scale",
  "data": {
    "scale_delta": 1.05
  }
}
```

### `open_palm`

```json
{
  "version": 1,
  "timestamp": 1712345678.123,
  "type": "open_palm"
}
```

## Stability Policy

- v1 is append-only for event fields
- Breaking changes require `version` increment
- Receivers should reject unknown versions
