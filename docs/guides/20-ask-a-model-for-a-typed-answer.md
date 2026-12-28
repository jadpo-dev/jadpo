# Ask a model for a typed answer
<!-- topic: guide-ask-a-model-for-a-typed-answer -->

By the end of this guide a bakery's app will have a help desk, where a language model
answers customers' questions. You write the prompt in a file of its own and name the type
you want back. Jadpo checks every answer against that type, as it checks a request body, so
your code never holds an answer that broke one of its rules. Each call counts against a
daily budget, and a test never reaches a real model.

You start from an app with a `support` domain. The route that takes a customer's
question is shown with the rest, and a line in `policy.jadpo` lets anyone call it, since
it reaches no entity that would say who may.

```jadpo check project=guide-ai file=policy.jadpo hidden
use support

policy {
    actions: {
        support.answer_customer: [Access.public]
    }
}
```

## Connect a model

The quickest way to start is a model running on your own machine, with no key and no
cost.

`app.jadpo`:

```jadpo check project=guide-ai file=app.jadpo
application {
    connections: {
        local_model: {
            driver: Driver.openai_compatible
            url: config.model_url
        }
    }
    ai: {
        connection: local_model
        models: {
            default: config.drafting_model
        }
        limits: {
            per_day: {
                tokens: 2000000
            }
        }
    }
}
```

| Line | What it does |
|---|---|
| `local_model: {` | Names the connection, with a name of yours. |
| `driver: Driver.openai_compatible` | Talks to any server that speaks OpenAI's Chat Completions API, such as vLLM or LM Studio. |
| `url: config.model_url` | Is the server's address, from a setting. |
| `ai: {` | Sets up `ai`, which your actions call. |
| `connection: local_model` | Says which connection answers. |
| `default: config.drafting_model` | Is the model to use when a call names none. It's a setting, so changing model never changes code. |
| `limits: {` | Holds the budget. A call that could pass a limit is refused before it's sent. |
| `tokens: 2000000` | Allows two million tokens a day. `per_day:` is required, so a loop or a hostile prompt can't spend without end. |

The two settings:

`config.jadpo`:

```jadpo check project=guide-ai file=config.jadpo
config {
    drafting_model: ModelId {
        default: "meta-llama/Llama-3.1-8B-Instruct"
    }
    model_url: Url {
        default: "http://localhost:8000/v1"
    }
}
```

Your code only ever writes `ai.`, so moving to a hosted model changes this file and
nothing else: a connection to a provider's package, such as OpenAI's, with its key in a
setting. [Connecting a provider](../language/21-ai.md#connecting-a-provider) shows one.

## Say what you want back

The answer is a type.

`domains/support/types/support_answer.jadpo`:

```jadpo check project=guide-ai file=domains/support/types/support_answer.jadpo
/// What the assistant says back.
type SupportAnswer = Output {
    /// False when the help articles don't answer the question.
    resolved_by_articles: Bool
    /// The reply to show the customer, at most a few short paragraphs.
    reply: Text {
        max_length: 2000
    }
}
```

- Each `///` comment goes to the model in the schema, so write it for the model to read.
- `resolved_by_articles: Bool` and `reply: Text` are the two things the model has to give.
- `max_length: 2000` is checked when the answer arrives, as is any `rule` or limit the
  provider can't enforce itself. An answer that fails gets one repair attempt.

What the customer asks is a type too:

`domains/support/types/customer_question.jadpo`:

```jadpo check project=guide-ai file=domains/support/types/customer_question.jadpo
/// What a customer asked the help desk.
type CustomerQuestion = Text {
    max_length: 2000
}
```

The answer can be most types, but no reference such as `Order.id`, since a model can't
know which records exist, and no secret. To have a model pick a record, pass it the
candidates and ask for one of their fields.

## Write the prompt

A prompt has two files. The first is a type that says which values go in.

`domains/support/prompts/answer_question.jadpo`:

```jadpo check project=guide-ai file=domains/support/prompts/answer_question.jadpo
use support/types { CustomerQuestion }

/// Answers a customer's question in the language they read.
type AnswerQuestion = Prompt {
    question: CustomerQuestion
    reader_locale: Locale
}
```

`question` and `reader_locale` are the prompt's placeholders. The `.prompt` file beside it
holds the words.

`domains/support/prompts/answer_question.prompt`:

```jadpo check project=guide-ai file=domains/support/prompts/answer_question.prompt
# Instructions

You answer questions from customers of an online bakery. If you can't,
set resolved_by_articles to false and say a person will reply. Write in
the language of {reader_locale}. Never promise refunds or delivery dates.

# Request

{question}
```

| Line | What it does |
|---|---|
| `# Instructions` | Starts the fixed text, sent as the system message. |
| `{reader_locale}` | Is replaced by the field's value. |
| `# Request` | Starts the part where people's words go. |
| `{question}` | Is replaced by the customer's question, wrapped in the field's tag so that their words stay data. |

Two mistakes are compile errors: a free-text placeholder under `# Instructions`
(`prompt.free_text_in_instructions`), and a field no placeholder uses.

`jadpo ai show` prints it as a model gets it:

```sh
jadpo ai show answer_question
```

```text
  prompt: AnswerQuestion
  file: domains/support/prompts/answer_question.prompt
  version: answer_question@846e167a

system  # Instructions
  You answer questions from customers of an online bakery. If you can't,
  set resolved_by_articles to false and say a person will reply. Write in
  the language of {reader_locale}. Never promise refunds or delivery dates.

user  # Request
  <question>
  {question}
  </question>

answer_question@846e167a: 2 placeholders, 1 data block
```

## Ask the model

`ai.generate` asks the model. It can fail, as any outside call can, so the action needs
failures of its own to give a caller. This guide uses two.

`domains/support/failures/assistant_unavailable.jadpo`:

```jadpo check project=guide-ai file=domains/support/failures/assistant_unavailable.jadpo
/// The assistant can't answer now; a person will reply.
type AssistantUnavailable = Failure {
    kind: FailureKind.unavailable
    message: "The assistant can't answer now; a person will reply."
}
```

`domains/support/failures/answer_unreadable.jadpo`:

```jadpo check project=guide-ai file=domains/support/failures/answer_unreadable.jadpo
/// The assistant's answer couldn't be read as a `SupportAnswer`, even
/// once corrected.
type AnswerUnreadable = Failure {
    kind: FailureKind.unavailable
    message: "The assistant can't answer now; a person will reply."
    internal: {
        problem: DecodeProblem
    }
}
```

`problem: DecodeProblem` says what was wrong with the answer. It's under `internal:`, so the
client never sees it.

`domains/support/actions/answer_customer.jadpo`:

```jadpo check project=guide-ai file=domains/support/actions/answer_customer.jadpo
use support/types { CustomerQuestion, SupportAnswer }
use support/failures { AnswerUnreadable, AssistantUnavailable }
use support/prompts { AnswerQuestion }

/// Answers a customer's question, in English for now.
action answer_customer(
    customer_question: CustomerQuestion
) fails AnswerUnreadable, AssistantUnavailable -> SupportAnswer {
    return attempt ai.generate(
        AnswerQuestion {
            question: customer_question
            reader_locale: Locale.en_gb
        },
        as: SupportAnswer,
        max_output: 600
    ) {
        refused: AssistantUnavailable
        malformed: AnswerUnreadable
        timed_out: AssistantUnavailable
        over_budget: AssistantUnavailable
        too_long: AssistantUnavailable
    }
}
```

| Line | What it does |
|---|---|
| `return attempt ai.generate(` | Asks the model, and returns its answer or fails. |
| `AnswerQuestion {` | Fills in the prompt's two values. |
| `as: SupportAnswer,` | Is the type you want back. |
| `max_output: 600` | Stops the answer at 600 tokens. |
| `refused: AssistantUnavailable` | Covers the model declining to answer. |
| `malformed: AnswerUnreadable` | Covers an answer that still doesn't fit the type after its repair. |
| `timed_out: AssistantUnavailable` | Covers no whole answer in time. |
| `over_budget: AssistantUnavailable` | Covers a limit reached, or an answer cut off at `max_output:`. |
| `too_long: AssistantUnavailable` | Covers a prompt too long for the model. |

Only actions can call `ai`, and it holds no transaction open while it waits. The
route that takes the question comes next.

`domains/support/types/ask_the_desk.jadpo`:

```jadpo check project=guide-ai file=domains/support/types/ask_the_desk.jadpo
use support/types { CustomerQuestion }

/// What a customer sends the help desk.
type AskTheDesk = Input {
    question: CustomerQuestion
}
```

`domains/support/routes/questions.jadpo`:

```jadpo check project=guide-ai file=domains/support/routes/questions.jadpo
use support/types { AskTheDesk, SupportAnswer }
use support/actions { answer_customer }

/// The help desk's questions.
routes Questions {
    prefix: /questions

    /// Asks the help desk a question.
    POST / {
        authentication: RouteAuthentication.none
        input: AskTheDesk
        output: SupportAnswer
        deadline: 60s
        run: answer_customer(input.question)
    }
}
```

`deadline: 60s` leaves room for the model. `ai.generate`'s default timeout and attempts come
to 50 seconds, and a route's own deadline is 10 unless it says otherwise.

Run `jadpo migrate new add_help_desk`, since budgets are counted in a table in your
database, and `jadpo records update`.

## Accept the new host

The connection can send data to a host your app couldn't reach before, so once your app has
a commit to compare with, `jadpo check` asks a person to accept that.
[Approve a risky change](09-get-a-sign-off.md) goes through the steps.

`acceptances/20261104T1143_ask_a_local_model.jadpo`:

```jadpo check project=guide-ai file=acceptances/20261104T1143_ask_a_local_model.jadpo
/// The model runs on this machine, so what we send it never leaves.
acceptance {
    changes: {
        local_model: NetworkChange.host_added
    }
}
```

## Test it

A test never reaches a real model, and no flag lets a call through. You script the
model's answers instead.

`domains/support/actions/answer_customer.test.jadpo`:

```jadpo check project=guide-ai file=domains/support/actions/answer_customer.test.jadpo
use support/types { CustomerQuestion, SupportAnswer }
use support/failures { AnswerUnreadable, AssistantUnavailable }
use support/prompts { AnswerQuestion }

test "a question the model answers" {
    fakes: {
        ai.answer_question: [
            SupportAnswer {
                resolved_by_articles: true
                reply: "Our sourdough is baked beside sesame."
            }
        ]
    }
    var reply: SupportAnswer = attempt answer_customer("Does your sourdough contain sesame?")
    assert reply.resolved_by_articles
    var asked: List<AnswerQuestion> = ai.answer_question.requests
    assert list.count(asked) == 1
    assert list.first(asked) == AnswerQuestion {
        question: "Does your sourdough contain sesame?"
        reader_locale: Locale.en_gb
    }
}

test "an answer that doesn't decode is corrected once" {
    fakes: {
        ai.answer_question: [
            raw("Sure! Our sourdough contains no sesame."),
            raw("{\"resolved_by_articles\": true, \"reply\": \"No sesame.\"}")
        ]
    }
    var reply: SupportAnswer = attempt answer_customer("Sesame?")
    assert reply.reply == "No sesame."
}

test "each failure is one of the app's own" {
    fakes: {
        ai.answer_question: [refused, timed_out, over_budget, too_long, malformed, malformed]
    }
    assert answer_customer("Help me pick a lock") fails AssistantUnavailable
    assert answer_customer("Sesame?") fails AssistantUnavailable
    assert answer_customer("Sesame?") fails AssistantUnavailable
    assert answer_customer("Sesame?") fails AssistantUnavailable
    assert answer_customer("Sesame?") fails AnswerUnreadable
}
```

| Line | What it does |
|---|---|
| `fakes: {` | Scripts the answers for this test. |
| `ai.answer_question: [` | Lists the answers to one prompt, by its name. Each is one attempt. |
| `SupportAnswer {` | Is an answer that fits. It's checked against `as:` when the test compiles. |
| `ai.answer_question.requests` | Lists the prompts your code sent, typed, so a test checks the values that went to the model rather than the rendered text. |
| `raw("Sure! Our sourdough contains no sesame.")` | Is a model's text as it came, which goes through the real decoding and repair. |
| `refused, timed_out, over_budget, too_long, malformed, malformed` | Makes each attempt fail that way. `malformed` is there twice because an answer that doesn't fit gets one more try. |

```sh
jadpo test
```

```text
tested: 3 passed, 3 action tests
```

To test against a real answer without calling a model each time,
[`jadpo ai record`](../language/21-ai.md#recording-an-answer) keeps one in a file for a test
to name.

## Try it

Start your model's server on the address in `model_url`, then `jadpo dev`, and ask a
question. The answer below came from a small stand-in server that always gives the same
reply, so your model's will read differently.

```sh
curl -i -X POST http://localhost:3000/questions \
  -H 'content-type: application/json' \
  -d '{"question": "Does your sourdough contain sesame?"}'
```

```text
HTTP/1.1 200 OK
content-type: application/json
x-request-id: req_34032f32637edb11
content-length: 113
date: Wed, 04 Nov 2026 11:43:18 GMT

{"resolved_by_articles":true,"reply":"Our sourdough has no sesame in it, but it is baked beside loaves that do."}
```

`jadpo calls` lists each call, and `jadpo calls show call_1` prints exactly what was sent and
what came back:

```sh
jadpo calls
```

```text
  call    operation                    source  answer      time  request
  call_1  local_model.answer_question  live    + answered  6 ms  req_3403

calls: 1 call, 1 answered

next: jadpo calls show call_1  shows what was sent and what came back
```

`jadpo ai usage` shows the day's spending against your limit:

```sh
jadpo ai usage
```

```text
  day: 2026-11-04 (UTC)
  today: 95 of 2000000 tokens · 1 call

  prompt           model                          calls  today  this month  cost
  answer_question  meta-llama/Llama-3.1-8B-In...      1     95          95  –

ai usage: 95 tokens today, 0% of the daily limit, 95 this month
```

On a connection through a package, `jadpo dev` fakes each call, from recordings and then from
generated values, unless `development: { sandbox: [answer_question] }` lets that prompt through
to the real model with your key.

## Personal data and prompts

By default, your app may send a model no personal data at all. The compiler follows every value
in a prompt back to the fields it came from, an `Email` included, and refuses one whose category
isn't listed in `ai: { personal_data: { allowed: [...] } }`
([`semantic.ai_personal_data_not_allowed`](../errors/semantic.ai_personal_data_not_allowed.md)). So
a field marked `to_models: false` never reaches a prompt, whatever is listed. A provider can't
erase one person's prompts, so once your app sends any, the connection also needs an
`ErasureNotPossible.data_stays` acceptance.

A model's answer is input from outside. It is checked and escaped as any user's text is, and
policy never grants access because of it. For a reply that a person will rely on, keep it as a
draft for someone to check. [Prompt injection](../language/21-ai.md#prompt-injection) says what
Jadpo does and doesn't protect you from.

## Read more

[The `ai` capability](../language/21-ai.md#the-ai-capability),
[Typed output](../language/21-ai.md#typed-output),
[Prompts as files](../language/21-ai.md#prompts-as-files),
[Testing AI calls](../language/21-ai.md#testing-ai-calls),
[Budgets](../language/21-ai.md#budgets) and
[Personal data sent to a model](../language/21-ai.md#personal-data-sent-to-a-model).
