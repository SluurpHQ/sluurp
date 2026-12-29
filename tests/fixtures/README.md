# Test fixtures

`school.schema.json` is a school's data model (organisations, classes, pupils,
staff, custody, grades and the rest), and `notice-mail.ts` a job over it. The
integration tests seed it: a model taken from a working application exercises
relations, composite uniqueness and cascade deletes in combinations that
hand-written fixtures tend to miss.
