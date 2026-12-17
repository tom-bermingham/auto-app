.names["stations.json"] as $names | [.levels["readings.json"][] | {name:$names[.station], m:(if (.cm|type) == "number" then .cm / 100 else null end)}]
