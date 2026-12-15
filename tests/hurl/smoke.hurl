# Read-only smoke checks: safe to run against pre-production or production.
GET {{host}}/api/health
HTTP 200
[Asserts]
jsonpath "$.status" == "ok"

GET {{host}}/api/quizzes
HTTP 200
[Asserts]
jsonpath "$[0].id" isString
jsonpath "$[0].title" isString
jsonpath "$[0].question_count" > 0

GET {{host}}/
HTTP 200
[Asserts]
header "Content-Type" contains "text/html"
body contains "/_app/immutable/"
