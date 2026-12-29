//! The social feed every project has: posts, replies, likes, follows, tags,
//! search.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::{Value, json};

const EDNA: &str = "edna@springfield.k12.us";
const HOOVER: &str = "hoover@springfield.k12.us";
const BART: &str = "bart@springfield.k12.us";
const LISA: &str = "lisa@springfield.k12.us";

async fn post(client: &crate::harness::Client, body: Value) -> Value {
    let (status, made) = client.post("/api/social/posts", &body).await;
    assert_eq!(status, 201, "{made}");
    made
}

fn bodies(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["body"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn posts_follows_likes_and_replies_make_a_feed() {
    let s = Server::start_with_plugins(&["social"]).await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let bart = s.login("users", BART, USER_PASSWORD).await;
    let (_, me) = edna.get("/api/auth/me").await;
    let edna_id = me["id"]
        .as_str()
        .or(me["record"]["id"].as_str())
        .unwrap_or_default()
        .to_string();

    let trip = post(
        &hoover,
        json!({ "body": "Museum trip on Friday! #trips #class4a", "feed": "school" }),
    )
    .await;
    post(
        &edna,
        json!({ "body": "Staff meeting moved to 4pm #staff", "feed": "staffroom" }),
    )
    .await;
    post(&bart, json!({ "body": "Eat my shorts", "feed": "class4a" })).await;

    // Signed out: only the feed that is open to anybody.
    let (status, open) = s.anon().get("/api/social/feed").await;
    assert_eq!(status, 200, "{open}");
    assert_eq!(
        bodies(&open),
        vec!["Museum trip on Friday! #trips #class4a"]
    );
    // Bart: the school's and his class's, newest first; not the staff room.
    let (_, all) = bart.get("/api/social/feed").await;
    assert_eq!(
        bodies(&all),
        vec!["Eat my shorts", "Museum trip on Friday! #trips #class4a"],
        "{all}"
    );
    // Staff: all three. One feed, with `in`.
    let (_, all) = edna.get("/api/social/feed").await;
    assert_eq!(bodies(&all).len(), 3, "{all}");
    let (_, one) = edna.get("/api/social/feed?in=staffroom").await;
    assert_eq!(bodies(&one), vec!["Staff meeting moved to 4pm #staff"]);
    // A feed one may not read is not there at all.
    let (status, _) = bart.get("/api/social/feed?in=staffroom").await;
    assert_eq!(status, 404);
    let (_, lisa_sees) = s
        .login("users", LISA, USER_PASSWORD)
        .await
        .get("/api/social/feed")
        .await;
    assert_eq!(
        bodies(&lisa_sees),
        vec!["Museum trip on Friday! #trips #class4a"],
        "4B does not read 4A"
    );

    // Following: whom Bart follows, and Bart.
    let (status, followed) = bart
        .post(
            &format!(
                "/api/social/people/{}/follow",
                trip["author"].as_str().unwrap()
            ),
            &json!({}),
        )
        .await;
    assert_eq!(status, 200, "{followed}");
    assert_eq!(followed["followers"], 1);
    assert_eq!(followed["followed"], true);
    let (_, mine) = bart.get("/api/social/feed?only=following").await;
    assert_eq!(
        bodies(&mine),
        vec!["Eat my shorts", "Museum trip on Friday! #trips #class4a"]
    );
    let (status, _) = s.anon().get("/api/social/feed?only=following").await;
    assert_eq!(status, 401);

    // A like is one per person, counted on the post, and the reader's own.
    let id = trip["id"].as_str().unwrap();
    for _ in 0..2 {
        let (status, liked) = bart
            .post(&format!("/api/social/posts/{id}/like"), &json!({}))
            .await;
        assert_eq!(status, 200, "{liked}");
        assert_eq!(liked["likes"], 1);
    }
    hoover
        .post(&format!("/api/social/posts/{id}/like"), &json!({}))
        .await;
    let (_, seen) = bart.get(&format!("/api/social/posts/{id}")).await;
    assert_eq!(seen["post"]["likes"], 2);
    assert_eq!(seen["post"]["liked"], true);
    let (_, seen) = edna.get(&format!("/api/social/posts/{id}")).await;
    assert_eq!(seen["post"]["liked"], false);

    // Replies: counted on the post, read as its thread, oldest first, and
    // kept out of the main feed.
    let first = post(
        &bart,
        json!({ "body": "Can we bring snacks?", "reply_to": id }),
    )
    .await;
    post(
        &edna,
        json!({ "body": "Yes, healthy ones.", "reply_to": first["id"] }),
    )
    .await;
    let (_, thread) = bart.get(&format!("/api/social/posts/{id}")).await;
    assert_eq!(thread["post"]["replies"], 1);
    assert_eq!(
        bodies(&json!({ "items": thread["replies"] })),
        vec!["Can we bring snacks?"]
    );
    let (_, deeper) = bart
        .get(&format!(
            "/api/social/posts/{}",
            first["id"].as_str().unwrap()
        ))
        .await;
    assert_eq!(deeper["above"][0]["id"], trip["id"]);
    assert_eq!(deeper["replies"][0]["body"], "Yes, healthy ones.");
    // An answer is in the feed of what it answers.
    assert_eq!(first["feed"], "school");
    let (_, all) = bart.get("/api/social/feed").await;
    assert_eq!(
        bodies(&all).len(),
        2,
        "replies stay out of the main feed: {all}"
    );

    // Tags: their pages, and what is trending.
    let (_, tagged) = bart.get("/api/social/feed?tag=trips").await;
    assert_eq!(
        bodies(&tagged),
        vec!["Museum trip on Friday! #trips #class4a"]
    );
    let (_, trending) = edna.get("/api/social/tags").await;
    let tags: Vec<&str> = trending["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["tag"].as_str().unwrap())
        .collect();
    assert!(
        tags.contains(&"trips") && tags.contains(&"staff"),
        "{trending}"
    );
    let (_, open_tags) = s.anon().get("/api/social/tags").await;
    assert!(
        !open_tags.to_string().contains("staff"),
        "a staff room tag leaked: {open_tags}"
    );
    let (_, bart_tags) = bart.get("/api/social/tags").await;
    assert!(!bart_tags.to_string().contains("staff"), "{bart_tags}");

    // Search: words, prefixes, no accents needed, members' posts for members.
    let (_, found) = edna.get("/api/social/feed?q=meet").await;
    assert_eq!(bodies(&found), vec!["Staff meeting moved to 4pm #staff"]);
    let (_, none) = bart.get("/api/social/feed?q=meeting").await;
    assert!(bodies(&none).is_empty());

    // Top: most liked first.
    let (_, top) = bart.get("/api/social/feed?sort=top").await;
    assert_eq!(bodies(&top)[0], "Museum trip on Friday! #trips #class4a");

    // Only the author edits; the author (or a superuser) deletes.
    let (status, _) = edna
        .send_json(
            reqwest::Method::PATCH,
            &format!("/api/social/posts/{id}"),
            &json!({ "body": "hacked" }),
        )
        .await;
    assert_eq!(status, 403);
    let (status, edited) = hoover
        .send_json(
            reqwest::Method::PATCH,
            &format!("/api/social/posts/{id}"),
            &json!({ "body": "Museum trip moved to Monday #trips" }),
        )
        .await;
    assert_eq!(status, 200, "{edited}");
    assert_eq!(edited["tags"], json!(["trips"]));
    assert!(edited["edited"].is_string());
    assert_eq!(bart.delete(&format!("/api/social/posts/{id}")).await, 403);
    assert_eq!(hoover.delete(&format!("/api/social/posts/{id}")).await, 204);
    let (status, _) = bart.get(&format!("/api/social/posts/{id}")).await;
    assert_eq!(status, 404);

    // A profile: counts, and how the two stand.
    let (_, profile) = bart
        .get(&format!(
            "/api/social/people/{}",
            first["author"].as_str().unwrap()
        ))
        .await;
    assert_eq!(profile["following"], 1, "{profile}");
    assert_eq!(profile["posts"], 2);
    let _ = edna_id;
}

#[tokio::test]
async fn a_collection_can_be_searched_through_its_searchable_fields() {
    let s = Server::start_with_plugins(&["social"]).await;
    let admin = s.admin();
    let (status, body) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "notes",
                "schema": [
                    { "name": "title", "type": "text", "searchable": true },
                    { "name": "body", "type": "text", "searchable": true },
                    { "name": "secret", "type": "text", "searchable": false }
                ],
                "rules": { "list": "", "view": "", "create": "" }
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    for (title, body, secret) in [
        ("Field trip", "The école visit", "alpha"),
        ("Staff notes", "Meeting minutes", "teaching"),
    ] {
        admin
            .post(
                "/api/collections/notes/records",
                &json!({ "title": title, "body": body, "secret": secret }),
            )
            .await;
    }
    let (_, found) = s
        .anon()
        .get("/api/collections/notes/records?search=ecole")
        .await;
    assert_eq!(found["totalItems"], 1, "{found}");
    assert_eq!(found["items"][0]["title"], "Field trip");
    // Only the searchable fields: `teaching` is in no searchable field.
    let (_, none) = s
        .anon()
        .get("/api/collections/notes/records?search=teach")
        .await;
    assert_eq!(none["totalItems"], 0, "{none}");
    // An edit is found under its new words.
    let id = found["items"][0]["id"].as_str().unwrap();
    admin
        .patch(
            &format!("/api/collections/notes/records/{id}"),
            &json!({ "body": "A zoo visit" }),
        )
        .await;
    let (_, zoo) = s
        .anon()
        .get("/api/collections/notes/records?search=zoo")
        .await;
    assert_eq!(zoo["totalItems"], 1, "{zoo}");
    // A collection with nothing searchable says so.
    let (status, _) = s
        .anon()
        .get("/api/collections/notes/records?search=x&filter=")
        .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn a_search_ranks_what_it_finds_and_marks_the_words() {
    let s = Server::start_with_plugins(&["social"]).await;
    let admin = s.admin();
    let (status, body) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "notes",
                "schema": [
                    { "name": "title", "type": "text" },
                    { "name": "secret", "type": "text", "searchable": true, "visible": "@request.auth.roles ~ \"staff\"" }
                ],
                "rules": { "list": "", "view": "", "create": "" }
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    for title in ["Garden <b>party</b>", "Party party party", "Nothing here"] {
        admin
            .post("/api/collections/notes/records", &json!({ "title": title, "secret": "party" }))
            .await;
    }
    let (_, found) = s.anon().get("/api/collections/notes/records?search=party").await;
    assert_eq!(found["totalItems"], 3, "{found}");
    let first = &found["items"][0];
    assert_eq!(first["title"], "Party party party", "{found}");
    assert!(first["_score"].as_f64().unwrap() > found["items"][1]["_score"].as_f64().unwrap());
    assert_eq!(first["_highlight"]["title"], "<mark>Party</mark> <mark>party</mark> <mark>party</mark>");
    let garden = found["items"].as_array().unwrap().iter().find(|r| r["title"] == "Garden <b>party</b>").unwrap();
    assert_eq!(garden["_highlight"]["title"], "Garden &lt;b&gt;<mark>party</mark>&lt;/b&gt;");
    assert!(first["_highlight"].get("secret").is_none() && first.get("_sid").is_none(), "{first}");
    // A sort said outright wins over the rank.
    let (_, sorted) = s.anon().get("/api/collections/notes/records?search=party&sort=title").await;
    assert_eq!(sorted["items"][0]["title"], "Garden <b>party</b>", "{sorted}");
}

#[tokio::test]
async fn a_post_carries_uploads_and_says_what_its_link_is() {
    let s = Server::start_with_plugins(&["social"]).await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let bart = s.login("users", BART, USER_PASSWORD).await;
    let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];

    // Only pictures and videos, and never one a browser would run.
    let (status, _) = edna
        .post_bytes("/api/social/media", "image/svg+xml", b"<svg/>".to_vec())
        .await;
    assert_eq!(status, 400);
    let (status, _) = s
        .anon()
        .post_bytes("/api/social/media", "image/png", png.clone())
        .await;
    assert_eq!(status, 401);
    let (status, up) = edna
        .post_bytes("/api/social/media", "image/png", png.clone())
        .await;
    assert_eq!(status, 201, "{up}");
    let media = up["id"].as_str().unwrap().to_string();

    // Before it goes out, it is its uploader's alone.
    assert_eq!(
        bart.download(&format!("/api/social/media/{media}")).await.0,
        404
    );
    let (status, bytes, _) = edna.download(&format!("/api/social/media/{media}")).await;
    assert_eq!((status, bytes), (200, png.clone()));
    // Nobody attaches somebody else's upload.
    let (status, _) = bart
        .post(
            "/api/social/posts",
            &json!({ "body": "mine now", "media": [media], "feed": "class4a" }),
        )
        .await;
    assert_eq!(status, 400);

    // A class's post: its class sees its picture, others do not.
    let made = post(
        &edna,
        json!({ "body": "Class photo https://www.youtube.com/watch?v=abc&utm_source=x", "media": [media], "feed": "class4a" }),
    )
    .await;
    assert_eq!(made["media"], json!([media]));
    assert_eq!(
        made["preview"],
        json!({ "kind": "youtube", "url": "https://www.youtube.com/watch?v=abc", "id": "abc" })
    );
    assert_eq!(
        bart.download(&format!("/api/social/media/{media}")).await.0,
        200
    );
    assert_eq!(
        s.anon()
            .download(&format!("/api/social/media/{media}"))
            .await
            .0,
        404
    );

    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    assert_eq!(
        lisa.download(&format!("/api/social/media/{media}")).await.0,
        404
    );

    // A photo on its own is a post.
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let (_, up) = hoover
        .post_bytes("/api/social/media", "image/png", png)
        .await;
    let alone = post(
        &hoover,
        json!({ "body": "", "media": [up["id"]], "feed": "school" }),
    )
    .await;
    assert_eq!(alone["body"], "");
    assert_eq!(
        s.anon()
            .download(&format!("/api/social/media/{}", up["id"].as_str().unwrap()))
            .await
            .0,
        200
    );

    // What anybody may read is an RSS feed; the rest is not in it.
    post(
        &hoover,
        json!({ "body": "Open day on Saturday", "feed": "school" }),
    )
    .await;
    let (status, rss, headers) = s.anon().download("/api/social/rss").await;
    assert_eq!(status, 200);
    assert!(
        headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("application/rss+xml")
    );
    let rss = String::from_utf8(rss).unwrap();
    assert!(rss.contains("Open day on Saturday"), "{rss}");
    assert!(!rss.contains("Class photo"), "{rss}");
}

#[tokio::test]
async fn a_school_decides_who_may_read_post_pin_and_follow() {
    let s = Server::start_with_plugins(&["social"]).await;
    s.seed_school().await;
    let admin = s.admin();
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await; // the secretariat
    let bart = s.login("users", BART, USER_PASSWORD).await; // eleven, 4A
    let lisa = s.login("users", LISA, USER_PASSWORD).await; // nine, 4B

    // Only the secretariat posts to the whole school; anybody reads it.
    let (status, body) = edna
        .post(
            "/api/social/posts",
            &json!({ "body": "Hi all", "feed": "school" }),
        )
        .await;
    assert_eq!(status, 403, "{body}");
    let news = post(
        &hoover,
        json!({ "body": "School closes at noon", "feed": "school" }),
    )
    .await;
    let (status, _) = s
        .anon()
        .get(&format!(
            "/api/social/posts/{}",
            news["id"].as_str().unwrap()
        ))
        .await;
    assert_eq!(status, 200);
    // Anybody signed in answers it.
    let (status, _) = lisa
        .post(
            "/api/social/posts",
            &json!({ "body": "Yay", "reply_to": news["id"] }),
        )
        .await;
    assert_eq!(status, 201);

    // Each is told the feeds they may read, and what they may do in each.
    let (_, feeds) = bart.get("/api/social/feeds").await;
    let names: Vec<&str> = feeds["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["school", "class4a", "lostandfound"], "{feeds}");
    assert_eq!(feeds["items"][0]["may"]["post"], false);
    assert_eq!(
        feeds["items"][1]["may"]["post"], true,
        "eleven is old enough"
    );
    assert!(
        feeds["items"][0]["rules"].is_null(),
        "rules are the superuser's to see"
    );
    let (_, feeds) = lisa.get("/api/social/feeds").await;
    assert_eq!(feeds["items"][1]["id"], "class4b");
    assert_eq!(feeds["items"][1]["may"]["post"], false, "nine is not");
    let (status, _) = lisa
        .post(
            "/api/social/posts",
            &json!({ "body": "Too young", "feed": "class4b" }),
        )
        .await;
    assert_eq!(status, 403);
    let (status, _) = bart
        .post(
            "/api/social/posts",
            &json!({ "body": "Not my class", "feed": "class4b" }),
        )
        .await;
    assert_eq!(status, 404, "a feed one may not read is not there");

    // Setting feeds up is a superuser's, and a rule must compile.
    let (status, _) = edna
        .post("/api/social/feeds", &json!({ "name": "Maths club" }))
        .await;
    assert_eq!(status, 403);
    let (status, body) = admin
        .post(
            "/api/social/feeds",
            &json!({ "name": "Maths club", "read": "stuff =" }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    let (status, club) = admin
        .post("/api/social/feeds", &json!({ "name": "Maths club", "read": "@request.auth.staff = true || @request.auth.roles ~ \"maths\"" }))
        .await;
    assert_eq!(status, 201, "{club}");
    let club = club["id"].as_str().unwrap().to_string();
    let (status, _) = edna
        .post(
            "/api/social/posts",
            &json!({ "body": "Puzzle of the week", "feed": club }),
        )
        .await;
    assert_eq!(status, 201);
    let (status, _) = bart.get(&format!("/api/social/feed?in={club}")).await;
    assert_eq!(status, 404);
    assert_eq!(
        admin.delete(&format!("/api/social/feeds/{club}")).await,
        409,
        "it has posts"
    );

    // Pinning: the feed's pin rule; pinned posts lead its first page.
    let older = post(
        &hoover,
        json!({ "body": "Term dates are out", "feed": "school" }),
    )
    .await;
    post(&hoover, json!({ "body": "Lunch menu", "feed": "school" })).await;
    let pin = format!("/api/social/posts/{}/pin", older["id"].as_str().unwrap());
    let (status, _) = edna.post(&pin, &json!({})).await;
    assert_eq!(status, 403);
    let (status, pinned) = hoover.post(&pin, &json!({})).await;
    assert_eq!(status, 200, "{pinned}");
    assert!(pinned["pinned"].is_string());
    let (_, page) = bart.get("/api/social/feed?in=school").await;
    assert_eq!(page["pinned"][0]["body"], "Term dates are out", "{page}");
    assert!(
        !bodies(&page).contains(&"Term dates are out".to_string()),
        "not twice"
    );
    let (status, _) = hoover
        .send_json(reqwest::Method::DELETE, &pin, &json!({}))
        .await;
    assert_eq!(status, 200);
    let (_, page) = bart.get("/api/social/feed?in=school").await;
    assert_eq!(page["pinned"], json!([]));

    // An answer pinned leads its thread.
    let first = post(&bart, json!({ "body": "First!", "reply_to": older["id"] })).await;
    let answer = post(
        &hoover,
        json!({ "body": "Term starts 5 September", "reply_to": older["id"] }),
    )
    .await;
    let (status, _) = hoover
        .post(
            &format!("/api/social/posts/{}/pin", answer["id"].as_str().unwrap()),
            &json!({}),
        )
        .await;
    assert_eq!(status, 200);
    let (_, thread) = bart
        .get(&format!(
            "/api/social/posts/{}",
            older["id"].as_str().unwrap()
        ))
        .await;
    assert_eq!(thread["replies"][0]["id"], answer["id"], "{thread}");
    assert_eq!(thread["replies"][1]["id"], first["id"]);

    // Following people is in no feed: its rule is the project's.
    let (status, _) = admin
        .put(
            "/api/social/follow-rule",
            &json!({ "rule": "@request.auth.staff = true" }),
        )
        .await;
    assert_eq!(status, 200);
    let author = news["author"].as_str().unwrap();
    let (status, _) = lisa
        .post(&format!("/api/social/people/{author}/follow"), &json!({}))
        .await;
    assert_eq!(status, 403);
    let (status, _) = edna
        .post(&format!("/api/social/people/{author}/follow"), &json!({}))
        .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn staff_read_a_club_feed_a_superuser_posted_in() {
    let s = Server::start_with_plugins(&["social"]).await;
    s.seed_school().await;
    let admin = s.admin();
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, made) = admin
        .post(
            "/api/social/posts",
            &json!({ "body": "Puzzle", "feed": "mathemagic" }),
        )
        .await;
    assert_eq!(status, 201, "{made}");
    let (_, feeds) = edna.get("/api/social/feeds").await;
    let (status, page) = edna.get("/api/social/feed?in=mathemagic").await;
    assert_eq!(status, 200, "{page} {feeds}");
    assert_eq!(bodies(&page), vec!["Puzzle"], "{feeds}");
}

/// Posts found by meaning (`near`): closest first, each with its score, and
/// only from the feeds the reader may read.
#[tokio::test]
async fn posts_are_found_by_meaning_within_what_one_may_read() {
    let s = Server::start_with_plugins(&["social"]).await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let bart = s.login("users", BART, USER_PASSWORD).await;
    post(
        &hoover,
        json!({ "body": "Museum trip on Friday: bring a packed lunch", "feed": "school" }),
    )
    .await;
    post(
        &hoover,
        json!({ "body": "Chess club starts again on Tuesday", "feed": "school" }),
    )
    .await;
    post(
        &edna,
        json!({ "body": "Museum budget for the staff trip", "feed": "staffroom" }),
    )
    .await;

    let (status, found) = bart.get("/api/social/feed?near=museum%20trips").await;
    assert_eq!(status, 200, "{found}");
    let first = bodies(&found);
    assert_eq!(
        first[0], "Museum trip on Friday: bring a packed lunch",
        "{found}"
    );
    assert!(
        first.iter().all(|b| !b.contains("budget")),
        "not his to read: {found}"
    );
    assert!(
        found["items"][0]["_score"].as_f64().unwrap() > 0.0,
        "{found}"
    );

    let (_, staff) = edna.get("/api/social/feed?near=museum%20budget").await;
    assert_eq!(
        bodies(&staff)[0],
        "Museum budget for the staff trip",
        "{staff}"
    );
}
