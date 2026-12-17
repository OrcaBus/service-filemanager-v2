import { Construct } from 'constructs';
import { Duration, Stack, Validations } from 'aws-cdk-lib';
import { HttpMethod, HttpNoneAuthorizer } from 'aws-cdk-lib/aws-apigatewayv2';
import { HttpLambdaIntegration } from 'aws-cdk-lib/aws-apigatewayv2-integrations';
import { Platform } from 'aws-cdk-lib/aws-ecr-assets';
import { PolicyStatement } from 'aws-cdk-lib/aws-iam';
import { Architecture, DockerImageCode, DockerImageFunction } from 'aws-cdk-lib/aws-lambda';
import { LogGroup } from 'aws-cdk-lib/aws-logs';
import {
  DEFAULT_LOGS_CONFIG,
  getDefaultApiGatewayConfiguration,
  OrcaBusApiGateway,
} from '@orcabus/platform-cdk-constructs/api-gateway';
import { NamedLambdaRole } from '@orcabus/platform-cdk-constructs/named-lambda-role';
import { StageName } from '@orcabus/platform-cdk-constructs/shared-config/accounts';
import { APP_ROOT } from './constants';

/** A bucket the Query API reads. */
export interface Bucket {
  /** The bucket's name. */
  readonly bucket: string;
  /** The account that owns the bucket and its S3 Metadata tables. */
  readonly account: string;
  /** Whether the bucket uses Intelligent-Tiering's archive tiers. */
  readonly archiveTiers?: boolean;
}

/** A stage configuration in the Query API. */
export interface QueryApiConfig {
  /** The buckets the Query API reads. */
  readonly buckets: Bucket[];
}

/** The Query API props. */
export interface QueryApiProps extends QueryApiConfig {
  /** The stage deployed to. */
  readonly stage: StageName;
}

/** The name of the Query API role, which the table bucket policies match by prefix. */
export const QUERY_ROLE_NAME = 'orcabus-file-manager-v2-query-role';

/**
 * The function memory in MB.
 */
const MEMORY_SIZE = 10240;

/** The Query API domain name prefix. */
const DOMAIN_NAME_PREFIX = 'file-v2';

/**
 * The Query API, which is a Lambda function that reads the bucket S3 Metadata inventory tables.
 */
export class QueryApi extends Construct {
  constructor(scope: Construct, id: string, props: QueryApiProps) {
    super(scope, id);

    const role = new NamedLambdaRole(this, 'QueryRole', {
      name: QUERY_ROLE_NAME,
      description: 'Reads the S3 Metadata tables for the filemanager v2 Query API',
    });

    // Each account table bucket allows these roles in its policy. The role reads the
    // tables through it and not actual objects.
    const accounts = [...new Set(props.buckets.map((bucket) => bucket.account))].sort();
    const tableBuckets = accounts.map(
      (account) => `arn:aws:s3tables:${Stack.of(this).region}:${account}:bucket/aws-s3`
    );
    role.addToPolicy(
      new PolicyStatement({ actions: ['s3tables:GetTableBucket'], resources: tableBuckets })
    );
    role.addToPolicy(
      new PolicyStatement({
        actions: [
          's3tables:GetTable',
          's3tables:GetTableMetadataLocation',
          's3tables:GetTableData',
        ],
        resources: tableBuckets.map((tableBucket) => `${tableBucket}/table/*`),
      })
    );

    // The role only has permissions here, so it can only write to the function logs.
    const logGroup = new LogGroup(this, 'QueryFunctionLogs', {
      retention: DEFAULT_LOGS_CONFIG[props.stage].retention,
      removalPolicy: DEFAULT_LOGS_CONFIG[props.stage].removalPolicy,
    });
    logGroup.grantWrite(role);

    const queryFunction = new DockerImageFunction(this, 'QueryFunction', {
      code: DockerImageCode.fromImageAsset(APP_ROOT, {
        file: 'filemanager-api/Dockerfile',
        platform: Platform.LINUX_ARM64,
      }),
      architecture: Architecture.ARM_64,
      memorySize: MEMORY_SIZE,
      timeout: Duration.seconds(30),
      role,
      logGroup,
      environment: {
        FILEMANAGER_BUCKETS: JSON.stringify(props.buckets),
      },
    });

    // The API default authorizer is the Cognito JWT authorizer.
    const apiGateway = new OrcaBusApiGateway(this, 'ApiGateway', {
      apiName: 'FileManagerV2',
      customDomainNamePrefix: DOMAIN_NAME_PREFIX,
      ...getDefaultApiGatewayConfiguration(props.stage),
    });
    const integration = new HttpLambdaIntegration('QueryIntegration', queryFunction);
    apiGateway.httpApi.addRoutes({
      path: '/{proxy+}',
      methods: [HttpMethod.GET],
      integration,
    });
    const schemaRoutes = apiGateway.httpApi.addRoutes({
      path: '/schema/{proxy+}',
      methods: [HttpMethod.GET],
      integration,
      authorizer: new HttpNoneAuthorizer(),
    });

    for (const route of schemaRoutes) {
      Validations.of(route).acknowledge({
        id: 'AwsSolutions::AwsSolutions-APIG4',
        reason: 'The OpenAPI schema and Swagger UI are public, like the other OrcaBus services',
      });
    }
    Validations.of(Stack.of(this)).acknowledge({
      id: 'CloudFormation-Validate::W2001',
      reason: "The platform API Gateway construct looks up the authorization stack's Lambda",
    });
  }
}
