# Full API flow against a writable/seeded stack (CI e2e or local compose).
# Usage: tests/hurl/run.sh [base-url] [all]
# Variables host, username, username2 and password are supplied by run.sh/CI.

# Register a brand new user.
POST {{host}}/api/auth/register
Content-Type: application/json
{
  "username": "{{username}}",
  "password": "{{password}}"
}
HTTP 201
[Captures]
token: jsonpath "$.token"
[Asserts]
jsonpath "$.username" == "{{username}}"
jsonpath "$.token" isString

# Same username again -> 409 conflict.
POST {{host}}/api/auth/register
Content-Type: application/json
{
  "username": "{{username}}",
  "password": "{{password}}"
}
HTTP 409
[Asserts]
jsonpath "$.error" == "username already taken"

# Password too short -> 400 bad request.
POST {{host}}/api/auth/register
Content-Type: application/json
{
  "username": "{{username2}}",
  "password": "short"
}
HTTP 400
[Asserts]
jsonpath "$.error" == "password must be at least 6 characters"

# Wrong password -> 401 unauthorized.
POST {{host}}/api/auth/login
Content-Type: application/json
{
  "username": "{{username}}",
  "password": "wrong-password"
}
HTTP 401
[Asserts]
jsonpath "$.error" == "invalid username or password"

# Correct login -> token.
POST {{host}}/api/auth/login
Content-Type: application/json
{
  "username": "{{username}}",
  "password": "{{password}}"
}
HTTP 200
[Asserts]
jsonpath "$.username" == "{{username}}"
jsonpath "$.token" isString

# Protected endpoint without a token -> 401.
GET {{host}}/api/me/history
HTTP 401
[Asserts]
jsonpath "$.error" == "missing token"

# List seeded quizzes; capture the first quiz id.
GET {{host}}/api/quizzes
HTTP 200
[Captures]
quiz_id: jsonpath "$[0].id"
[Asserts]
jsonpath "$[0].title" isString
jsonpath "$[0].question_count" > 0

# Fetch quiz detail; options are returned but not correctness flags.
GET {{host}}/api/quizzes/{{quiz_id}}
Authorization: Bearer {{token}}
HTTP 200
[Asserts]
jsonpath "$.id" == "{{quiz_id}}"
jsonpath "$.questions[0].id" isString
jsonpath "$.questions[0].options[0].id" isString

# Start an in-progress attempt.
POST {{host}}/api/quizzes/{{quiz_id}}/attempt
Authorization: Bearer {{token}}
HTTP 200
[Captures]
in_progress_attempt_id: jsonpath "$.attempt_id"
[Asserts]
jsonpath "$.attempt_id" isString

# Submit it with no answers selected -> score 0.
POST {{host}}/api/quizzes/{{quiz_id}}/submit
Authorization: Bearer {{token}}
Content-Type: application/json
{
  "attempt_id": "{{in_progress_attempt_id}}",
  "answers": []
}
HTTP 200
[Captures]
attempt_id: jsonpath "$.attempt_id"
[Asserts]
jsonpath "$.attempt_id" == "{{in_progress_attempt_id}}"
jsonpath "$.score" == 0
jsonpath "$.total_questions" > 0
jsonpath "$.results[0].is_correct" == false
jsonpath "$.results[0].selected_option_id" == null
jsonpath "$.results[0].correct_option_id" isString

# Resubmitting the same attempt -> 409 conflict.
POST {{host}}/api/quizzes/{{quiz_id}}/submit
Authorization: Bearer {{token}}
Content-Type: application/json
{
  "attempt_id": "{{attempt_id}}",
  "answers": []
}
HTTP 409
[Asserts]
jsonpath "$.error" == "attempt already submitted"

# History includes the submitted attempt at the top.
GET {{host}}/api/me/history
Authorization: Bearer {{token}}
HTTP 200
[Asserts]
jsonpath "$[0].id" == "{{attempt_id}}"
jsonpath "$[0].score" == 0
jsonpath "$[0].submitted_at" isString

# Attempt review returns results with correct answer text.
GET {{host}}/api/attempts/{{attempt_id}}
Authorization: Bearer {{token}}
HTTP 200
[Asserts]
jsonpath "$.id" == "{{attempt_id}}"
jsonpath "$.score" == 0
jsonpath "$.results[0].correct_option_text" isString

# Another user cannot view the attempt (404, not 403, to avoid leaking ids).
POST {{host}}/api/auth/register
Content-Type: application/json
{
  "username": "{{username2}}",
  "password": "{{password}}"
}
HTTP 201
[Captures]
other_token: jsonpath "$.token"

GET {{host}}/api/attempts/{{attempt_id}}
Authorization: Bearer {{other_token}}
HTTP 404
[Asserts]
jsonpath "$.error" == "attempt not found"
