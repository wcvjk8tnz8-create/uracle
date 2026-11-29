Pod::Spec.new do |s|
  s.name             = 'UracleCore'
  s.version          = '0.1.0'
  s.summary          = 'Uracle Rust download core (static library)'
  s.homepage         = 'https://github.com/wcvjk8tnz8-create/uracle'
  s.license          = { :type => 'MIT', :file => 'LICENSE' }
  s.author           = { 'uracle' => 'uracle@example.com' }
  s.source           = { :git => 'https://github.com/wcvjk8tnz8-create/uracle.git', :tag => '0.1.0' }
  s.platform         = :ios, '12.0'
  s.static_framework = true
  s.vendored_frameworks = 'UracleCore.xcframework'
  s.pod_target_xcconfig = { 'OTHER_LDFLAGS' => '-ObjC' }
end
