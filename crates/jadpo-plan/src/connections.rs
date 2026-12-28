//! The connections table (area 11, "Connecting in `app.jadpo`"; chunk
//! 8.1d): every connection `connections:` declares, in name order, with
//! its driver, the settings that driver is built from and the targets it
//! runs on, read from what the checker found of each kind. A connection
//! whose settings don't read (a checked program has none) is left out.

use jadpo_check::data::ConnectionKind;
use jadpo_db::{Db, Project};
use jadpo_std::ai::AiUrl;
use jadpo_std::connections::{Connection, ConnectionDriver, DatabaseTls, SmtpServer};
use jadpo_std::email::SmtpHost;
use jadpo_std::receiving::CloudflareQueue;

/// The table of the connections `keeps` keeps, by name and kind: every
/// one but in a deployable's plan (chunk 8.1o3). Each setting is read
/// through `setting`.
pub(crate) fn table(
    db: &dyn Db,
    project: Project,
    setting: &dyn Fn(&str) -> Option<u32>,
    keeps: &dyn Fn(&str, &ConnectionKind) -> bool,
) -> Vec<Connection> {
    let declared = jadpo_check::data::connections(db, project);
    let mut kinds: Vec<(String, ConnectionKind)> = declared.declared.clone();
    // A project with no database connection keeps its entities in `main`
    // on PostgreSQL (area 5, "Stores").
    if declared.implied_main {
        kinds.push((
            jadpo_check::data::MAIN.to_string(),
            ConnectionKind::Postgres,
        ));
    }
    let urls = jadpo_check::config::connection_urls(db, project);
    let url = |name: &str| urls.url_of(name).and_then(|url| setting(&url.setting));
    let databases = jadpo_check::databases::database_connections(db, project);
    let files = jadpo_check::data::files_connections(db, project);
    let smtp = &jadpo_check::emails::smtp_connections(db, project).list;
    let s3 = &jadpo_check::s3::s3_connections(db, project).list;
    let models = &jadpo_check::ai::model_connections(db, project).list;
    let queues = &jadpo_check::receiving::cloudflare_queues(db, project).list;
    let limits = &jadpo_check::rate_limits::binding_connections(db, project).list;
    let packages = &jadpo_check::connections::package_connections(db, project).connections;
    let hooks = &jadpo_check::published::webhook_connections(db, project).list;
    let kafka = jadpo_check::kafka::kafka_connections(db, project);
    let matter = jadpo_check::matter::matter_connections(db, project);
    let sockets = jadpo_check::websocket::socket_connections(db, project);
    let brokers = jadpo_check::mqtt::broker_connections(db, project);
    let publishing = jadpo_check::published::publishing(db, project);
    let mut table: Vec<Connection> = kinds
        .iter()
        .filter(|(name, kind)| keeps(name, kind))
        .filter_map(|(name, kind)| {
            let driver = match kind {
                ConnectionKind::Postgres => ConnectionDriver::Postgres {
                    url: url(name),
                    tls: match databases.tls_of(name) {
                        jadpo_check::databases::DatabaseTls::Roots => DatabaseTls::Roots,
                        jadpo_check::databases::DatabaseTls::Authority(field) => {
                            DatabaseTls::Authority(setting(&field)?)
                        }
                        jadpo_check::databases::DatabaseTls::Off => DatabaseTls::Off,
                    },
                },
                // Its tables as the D1 driver reads them (chunk Q20).
                ConnectionKind::D1 => ConnectionDriver::D1 {
                    tables: jadpo_check::data::schema(db, project)
                        .stores
                        .get(name)
                        .map(jadpo_graph::sqlite::tables)
                        .unwrap_or_default(),
                },
                ConnectionKind::Redis => ConnectionDriver::Redis { url: url(name) },
                ConnectionKind::Memory => ConnectionDriver::Memory,
                ConnectionKind::Files
                    if files.iter().any(|store| {
                        store.name == *name && store.driver == jadpo_std::Driver::S3
                    }) =>
                {
                    let bucket = s3.iter().find(|bucket| bucket.name == *name)?;
                    let said = |written: &jadpo_check::s3::S3Text| match written {
                        jadpo_check::s3::S3Text::Setting(field) => {
                            setting(field).map(jadpo_std::connections::Said::Setting)
                        }
                        jadpo_check::s3::S3Text::Written(text) => {
                            Some(jadpo_std::connections::Said::Written(text.clone()))
                        }
                    };
                    ConnectionDriver::S3(Box::new(jadpo_std::connections::S3Bucket {
                        host: said(bucket.host.as_ref()?)?,
                        region: said(bucket.region.as_ref()?)?,
                        bucket: said(bucket.bucket.as_ref()?)?,
                        key_id: setting(bucket.key_id.as_deref()?)?,
                        secret: setting(bucket.secret.as_deref()?)?,
                    }))
                }
                ConnectionKind::Files => {
                    let store = files.iter().find(|store| store.name == *name);
                    ConnectionDriver::Disk {
                        path: store.and_then(|store| store.path.clone()),
                        floor: store.map_or(jadpo_std::files::DEFAULT_FREE_SPACE_FLOOR, |store| {
                            store.floor
                        }),
                    }
                }
                ConnectionKind::Smtp => {
                    let server = smtp.iter().find(|server| server.name == *name)?;
                    ConnectionDriver::Smtp(SmtpServer {
                        host: match server.host.as_ref()? {
                            jadpo_check::emails::SmtpHost::Setting(name) => {
                                SmtpHost::Setting(setting(name)?)
                            }
                            jadpo_check::emails::SmtpHost::Written(host) => {
                                SmtpHost::Written(host.clone())
                            }
                        },
                        port: server.port,
                        username: server.username.as_deref().and_then(setting),
                        password: server.password.as_deref().and_then(setting),
                    })
                }
                ConnectionKind::Model => {
                    let model = models.iter().find(|model| model.name == *name)?;
                    ConnectionDriver::OpenAiCompatible {
                        url: match model.url.as_ref()? {
                            jadpo_check::ai::ModelUrl::Setting(name) => {
                                AiUrl::Setting(setting(name)?)
                            }
                            jadpo_check::ai::ModelUrl::Written(text) => {
                                AiUrl::Written(text.clone())
                            }
                        },
                    }
                }
                ConnectionKind::CloudflareQueue => {
                    let queue = queues.iter().find(|queue| queue.name == *name)?;
                    match &queue.dead_letter_queue {
                        Some(dead_letter_queue) => {
                            ConnectionDriver::CloudflareQueues(CloudflareQueue {
                                queue: queue.queue.clone(),
                                dead_letter_queue: dead_letter_queue.clone(),
                            })
                        }
                        // A queue the app publishes to (chunk J5).
                        None => ConnectionDriver::CloudflareQueueProducer(
                            jadpo_std::publishing::QueueProducer {
                                queue: queue.queue.clone(),
                                binding: jadpo_std::publishing::producer_binding(name),
                            },
                        ),
                    }
                }
                ConnectionKind::CloudflareRateLimits => ConnectionDriver::CloudflareRateLimits {
                    namespace: limits
                        .iter()
                        .find(|connection| connection.name == *name)?
                        .namespace,
                },
                ConnectionKind::Package => {
                    let connection = packages.iter().find(|known| known.name == *name)?;
                    ConnectionDriver::Package(Box::new(crate::providers::connection_plan(
                        db, project, connection, setting,
                    )))
                }
                ConnectionKind::Webhook => {
                    let hook = hooks.iter().find(|hook| hook.name == *name)?;
                    ConnectionDriver::Webhook(jadpo_std::publishing::WebhookTarget {
                        url: match hook.url.as_ref()? {
                            jadpo_check::published::HookUrl::Setting(name) => {
                                jadpo_std::connections::Said::Setting(setting(name)?)
                            }
                            jadpo_check::published::HookUrl::Written(url) => {
                                jadpo_std::connections::Said::Written(url.clone())
                            }
                        },
                        secret: setting(hook.secret.as_deref()?)?,
                    })
                }
                ConnectionKind::Kafka => {
                    let topic = kafka.named(name).filter(|topic| topic.complete)?;
                    let said = |written: &jadpo_check::kafka::KafkaText| match written {
                        jadpo_check::kafka::KafkaText::Setting(field) => {
                            setting(field).map(jadpo_std::connections::Said::Setting)
                        }
                        jadpo_check::kafka::KafkaText::Written(text) => {
                            Some(jadpo_std::connections::Said::Written(text.clone()))
                        }
                    };
                    let credential = match &topic.credential {
                        Some(credential) => Some(jadpo_std::kafka::KafkaCredential {
                            mechanism: credential.mechanism,
                            username: said(&credential.username)?,
                            password: setting(&credential.password)?,
                        }),
                        None => None,
                    };
                    ConnectionDriver::Kafka(Box::new(jadpo_std::kafka::KafkaPlan {
                        brokers: said(topic.brokers.as_ref()?)?,
                        topic: said(topic.topic.as_ref()?)?,
                        group: match &topic.group {
                            Some(group) => Some(said(group)?),
                            None => None,
                        },
                        credential,
                        tls: match &topic.tls {
                            jadpo_check::databases::DatabaseTls::Roots => DatabaseTls::Roots,
                            jadpo_check::databases::DatabaseTls::Authority(field) => {
                                DatabaseTls::Authority(setting(field)?)
                            }
                            jadpo_check::databases::DatabaseTls::Off => DatabaseTls::Off,
                        },
                    }))
                }
                // The fabric's setting, the name other apps show, the
                // interface devices are found on (chunk MT1), whether test
                // devices may join (chunk MT2) and the Wi-Fi and Thread
                // networks a new device is given (chunks MT8 and MT9).
                ConnectionKind::Matter => {
                    let found = matter.named(name).filter(|found| found.complete)?;
                    ConnectionDriver::Matter(Box::new(jadpo_std::matter::MatterPlan {
                        fabric: setting(found.fabric.as_ref()?)?,
                        label: found.label.clone(),
                        interface: match &found.interface {
                            Some(jadpo_check::matter::MatterText::Setting(field)) => {
                                Some(jadpo_std::connections::Said::Setting(setting(field)?))
                            }
                            Some(jadpo_check::matter::MatterText::Written(text)) => {
                                Some(jadpo_std::connections::Said::Written(text.clone()))
                            }
                            None => None,
                        },
                        test_devices: found.test_devices,
                        wifi: match &found.wifi {
                            Some(wifi) => Some(jadpo_std::matter::MatterWifi {
                                ssid: setting(&wifi.ssid)?,
                                password: setting(&wifi.password)?,
                            }),
                            None => None,
                        },
                        thread: match &found.thread {
                            Some(thread) => Some(jadpo_std::matter::MatterThread {
                                dataset: setting(&thread.dataset)?,
                                radio: match &thread.radio {
                                    Some(radio) => Some(setting(radio)?),
                                    None => None,
                                },
                                border_router: thread.border_router.is_some(),
                            }),
                            None => None,
                        },
                        // Filled in once the JSON codecs are numbered.
                        device_json: None,
                        events: jadpo_std::matter::MatterEvents::default(),
                        timeout_ms: found.timeout_ms,
                        rate_limit: found.rate_limit,
                        retention: match &found.retention {
                            Some(field) => Some(setting(field)?),
                            None => None,
                        },
                        // Filled in with the events, from `receiving:`.
                        min_interval_ms: jadpo_std::matter::MIN_INTERVAL_MS,
                        max_interval_ms: jadpo_std::matter::MAX_INTERVAL_MS,
                    }))
                }
                ConnectionKind::WebSocket => {
                    use jadpo_check::websocket::{SocketCredential, SocketText};
                    let socket = sockets.named(name).filter(|socket| socket.complete)?;
                    let said = |written: &SocketText| match written {
                        SocketText::Setting(field) => {
                            setting(field).map(jadpo_std::connections::Said::Setting)
                        }
                        SocketText::Written(text) => {
                            Some(jadpo_std::connections::Said::Written(text.clone()))
                        }
                    };
                    let credential = match &socket.credential {
                        Some(SocketCredential::Bearer(field)) => Some(
                            jadpo_std::websocket::WebSocketCredential::Bearer(setting(field)?),
                        ),
                        Some(SocketCredential::Basic { username, password }) => {
                            Some(jadpo_std::websocket::WebSocketCredential::Basic {
                                username: said(username)?,
                                password: setting(password)?,
                            })
                        }
                        None => None,
                    };
                    ConnectionDriver::WebSocket(Box::new(jadpo_std::websocket::WebSocketPlan {
                        address: said(socket.address.as_ref()?)?,
                        private_network: socket.private_network,
                        tls: match &socket.tls {
                            jadpo_check::databases::DatabaseTls::Roots => DatabaseTls::Roots,
                            jadpo_check::databases::DatabaseTls::Authority(field) => {
                                DatabaseTls::Authority(setting(field)?)
                            }
                            jadpo_check::databases::DatabaseTls::Off => DatabaseTls::Off,
                        },
                        credential,
                        protocol: match &socket.protocol {
                            Some(protocol) => Some(said(protocol)?),
                            None => None,
                        },
                    }))
                }
                ConnectionKind::Mqtt => {
                    use jadpo_check::websocket::SocketText;
                    let broker = brokers.named(name).filter(|broker| broker.complete)?;
                    let said = |written: &SocketText| match written {
                        SocketText::Setting(field) => {
                            setting(field).map(jadpo_std::connections::Said::Setting)
                        }
                        SocketText::Written(text) => {
                            Some(jadpo_std::connections::Said::Written(text.clone()))
                        }
                    };
                    let credential = match &broker.credential {
                        Some(credential) => Some(jadpo_std::mqtt::MqttCredential {
                            username: said(&credential.username)?,
                            password: setting(&credential.password)?,
                        }),
                        None => None,
                    };
                    // Each topic its events are published to, with the
                    // members its levels and `payload_field:` are filled
                    // from (chunk WS5).
                    let published = publishing
                        .list
                        .iter()
                        .find(|known| known.connection == *name);
                    let topics = published
                        .map(|published| {
                            published
                                .topics
                                .iter()
                                .map(|topic| {
                                    let names = crate::mqtt::named(
                                        &topic.topic,
                                        topic.payload_field.as_deref(),
                                    );
                                    jadpo_std::mqtt::TopicPlan {
                                        topic: topic.topic.clone(),
                                        payload_field: topic.payload_field.clone(),
                                        qos: topic.qos,
                                        retain: topic.retain,
                                        events: published
                                            .events
                                            .iter()
                                            .filter(|event| topic.events.contains(&event.key))
                                            .map(|event| jadpo_std::mqtt::TopicEvent {
                                                type_name: event.type_name.clone(),
                                                members: crate::mqtt::given(
                                                    db, project, &event.key, &names,
                                                )
                                                .into_iter()
                                                .map(|given| (given.field, given.member))
                                                .collect(),
                                            })
                                            .collect(),
                                    }
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    ConnectionDriver::Mqtt(Box::new(jadpo_std::mqtt::MqttPlan {
                        address: said(broker.address.as_ref()?)?,
                        private_network: broker.private_network,
                        tls: match &broker.tls {
                            jadpo_check::databases::DatabaseTls::Roots => DatabaseTls::Roots,
                            jadpo_check::databases::DatabaseTls::Authority(field) => {
                                DatabaseTls::Authority(setting(field)?)
                            }
                            jadpo_check::databases::DatabaseTls::Off => DatabaseTls::Off,
                        },
                        client_id: said(broker.client_id.as_ref()?)?,
                        credential,
                        version: broker.version,
                        publishing: topics,
                    }))
                }
                // A sign-in provider is identity's, read by its settings'
                // names (area 8, "Providers"; chunk A7b).
                ConnectionKind::SignIn | ConnectionKind::Other => return None,
            };
            Some(Connection::new(name.clone(), driver))
        })
        .collect();
    table.sort_by(|a, b| a.name.cmp(&b.name));
    table.dedup_by(|a, b| a.name == b.name);
    table
}
