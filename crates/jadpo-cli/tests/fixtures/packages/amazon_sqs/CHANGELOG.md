# Changelog

## 1.0.0

- first release

Reads an SQS queue through the `receiving` capability: each message becomes
the app's event, and is deleted once that event is kept.
It publishes the app's events through the `publishing` capability too, each
as one message sent with `SendMessage`.
